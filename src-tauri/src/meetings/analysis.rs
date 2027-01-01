//! The on-device analysis of a meeting: the words the local recogniser heard
//! on each track, with their times, and who spoke when on one track. It is
//! saved as `analysis.json` next to the tracks, so the transcript can be
//! rebuilt without running the models again.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

use super::dead_air::Heard;
use super::helper::{self, AnalysisSupport, Ended};
use super::merge::Track;
use super::models::Models;
use super::paths;
use super::protocol::{timed_words, ErrorCode, Message, Phase, Turn, Word};
use super::store::SpeakerAnalysis;
use crate::local_models::manifest::Asr;
use crate::ProcessingOperation;

pub const ANALYSIS_FILE: &str = "analysis.json";
/// A 3-hour meeting takes a few minutes; this only catches a hung helper.
#[cfg_attr(target_os = "windows", allow(dead_code))]
const ANALYZE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// System audio where this many words were heard holds the remote side of
/// a call, however long the user spoke. A ringtone or a chime gives next to
/// none; 45 seconds of questions give about a hundred.
const REMOTE_WORDS: usize = 15;

/// The track whose voices are told apart, from the words heard on each:
/// system audio when the remote side of a call spoke there, that much or
/// more than the microphone, else the microphone, where every voice of a
/// meeting held in a room is. Without the words of both tracks, `by_levels`
/// decides.
pub fn diarized_track(words: &BTreeMap<Track, Vec<Word>>, by_levels: Track) -> Track {
    let heard = |track| words.get(&track).map(|words| timed_words(words).len());
    match (heard(Track::Mic), heard(Track::System)) {
        (Some(mic), Some(system)) if system >= REMOTE_WORDS || system > mic => Track::System,
        (Some(_), Some(_)) => Track::Mic,
        _ => by_levels,
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Analysis {
    pub words: BTreeMap<Track, Vec<Word>>,
    /// The track whose speakers were told apart, and its turns.
    pub diarized: Option<Track>,
    pub turns: Option<Vec<Turn>>,
    /// The helper finished: running it again would give the same result.
    pub complete: bool,
    /// The helper found the models missing.
    #[serde(default)]
    pub models_missing: bool,
}

impl Analysis {
    pub fn absorb(&mut self, message: Message) {
        match message {
            Message::Words { track, words } => {
                self.words.insert(track, words);
            }
            Message::Diarization { track, segments } if Some(track) == self.diarized => {
                self.turns = Some(segments);
            }
            Message::Error { stage, code, .. } => {
                log::warn!("Meeting analysis: {stage} failed ({code:?})");
                if code == ErrorCode::ModelMissing {
                    self.models_missing = true;
                }
            }
            _ => {}
        }
    }

    /// How the speakers can be told apart with this analysis. Turns that
    /// name nobody did not tell anyone apart.
    pub fn outcome(&self) -> SpeakerAnalysis {
        if self.turns.as_ref().is_some_and(|turns| !turns.is_empty()) {
            SpeakerAnalysis::Separated
        } else if self.models_missing {
            SpeakerAnalysis::NoModels
        } else {
            SpeakerAnalysis::Failed
        }
    }

    /// A finished analysis saved earlier, if any.
    pub fn load(dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(dir.join(ANALYSIS_FILE)).ok()?;
        serde_json::from_str::<Self>(&text)
            .inspect_err(|error| log::warn!("Ignoring an unreadable meeting analysis: {error}"))
            .ok()
            .filter(|analysis| analysis.complete)
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        let path = dir.join(ANALYSIS_FILE);
        let partial = dir.join(format!("{ANALYSIS_FILE}.partial"));
        std::fs::write(&partial, serde_json::to_vec(self)?)?;
        std::fs::rename(partial, path)?;
        Ok(())
    }
}

pub struct AnalysisRequest {
    pub tracks: Vec<(Track, PathBuf)>,
    /// The track whose voices are told apart when the words heard on device
    /// cannot say (`diarized_track`).
    pub by_levels: Track,
}

pub enum AnalyzerOutcome {
    /// Nothing ran: one speaker per track.
    Unavailable(SpeakerAnalysis),
    Ran(Analysis),
    Cancelled,
}

pub type AnalyzeFuture = Pin<Box<dyn Future<Output = AnalyzerOutcome> + Send>>;

pub trait Analyzer: Send + Sync + 'static {
    fn analyze(&self, request: AnalysisRequest, operation: ProcessingOperation) -> AnalyzeFuture;
}

/// The analyzer this platform runs: the helper process on a Mac, the models
/// in the app on Windows (`analysis_cpp`).
pub fn platform_analyzer(models: Arc<Models>) -> Arc<dyn Analyzer> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Arc::new(super::analysis_cpp::CppAnalyzer { models })
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    {
        Arc::new(HelperAnalyzer {
            models,
            support: helper::support(),
        })
    }
}

/// Runs the analysis in `murmur-meetings-helper` with the downloaded models.
/// Windows has no helper: it runs the models in the app (`analysis_cpp`).
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub struct HelperAnalyzer {
    pub models: Arc<Models>,
    pub support: AnalysisSupport,
}

impl Analyzer for HelperAnalyzer {
    fn analyze(&self, request: AnalysisRequest, operation: ProcessingOperation) -> AnalyzeFuture {
        let models = Arc::clone(&self.models);
        let support = self.support;
        Box::pin(async move {
            if support != AnalysisSupport::Available {
                return AnalyzerOutcome::Unavailable(SpeakerAnalysis::Unsupported);
            }
            // A download started with the meeting may still be finishing.
            if !models.wait_ready(&operation).await {
                return if operation.is_cancelled() {
                    AnalyzerOutcome::Cancelled
                } else {
                    AnalyzerOutcome::Unavailable(SpeakerAnalysis::NoModels)
                };
            }
            let Some(program) = helper::helper_path() else {
                log::error!("The meetings helper is missing from the app");
                return AnalyzerOutcome::Ran(Analysis::default());
            };
            let started = std::time::Instant::now();
            let (mut analysis, ended, asr) =
                analyze_on_the_model_in_use(&program, &models, &request, &operation).await;
            match ended {
                Some(Ended::Done) => analysis.complete = true,
                Some(Ended::Cancelled) => return AnalyzerOutcome::Cancelled,
                Some(ended) => log::warn!("Meeting analysis ended early: {ended:?}"),
                None => {}
            }
            if analysis.models_missing {
                // Run again once the models are back.
                analysis.complete = false;
                models.invalidate(asr);
            }
            log::info!(
                "Meeting analysis: {:?} in {:.1} s",
                analysis.outcome(),
                started.elapsed().as_secs_f32()
            );
            AnalyzerOutcome::Ran(analysis)
        })
    }
}

/// `analyze_and_diarize` with the speech model the folder names, and the
/// model it ran. When the switch to the current model deleted the previous
/// one before the helper opened it, it runs again on the current one
/// (`runs_again`).
#[cfg_attr(target_os = "windows", allow(dead_code))]
async fn analyze_on_the_model_in_use(
    program: &Path,
    models: &Models,
    request: &AnalysisRequest,
    operation: &ProcessingOperation,
) -> (Analysis, Option<Ended>, Asr) {
    let asr = crate::local_models::asr_in_use(models.dir());
    let (analysis, ended) = analyze_and_diarize(program, models, asr, request, operation).await;
    let now = crate::local_models::asr_in_use(models.dir());
    if !runs_again(
        ended,
        analysis.models_missing,
        asr,
        now,
        operation.is_cancelled(),
    ) {
        return (analysis, ended, asr);
    }
    let (analysis, ended) = analyze_and_diarize(program, models, now, request, operation).await;
    (analysis, ended, now)
}

/// Whether a run on `ran` goes again on `now`: only when the helper stopped
/// by itself after finding the models missing, the folder names another
/// model since, and the analysis was not cancelled. A cancel, a timeout or a
/// helper that could not start ends the analysis there.
#[cfg_attr(target_os = "windows", allow(dead_code))]
fn runs_again(
    ended: Option<Ended>,
    models_missing: bool,
    ran: Asr,
    now: Asr,
    cancelled: bool,
) -> bool {
    matches!(ended, Some(Ended::Done | Ended::Crashed))
        && models_missing
        && ran != now
        && !cancelled
}

/// The track whose voices will be told apart, once the words heard so far
/// settle it: enough of them on system audio, or a single track. The final
/// word stays `diarized_track`'s, on the words of every track.
#[cfg_attr(target_os = "windows", allow(dead_code))]
fn settled_track(words: &BTreeMap<Track, Vec<Word>>, request: &AnalysisRequest) -> Option<Track> {
    if request.tracks.len() == 1 {
        return Some(request.by_levels);
    }
    let system = words.get(&Track::System)?;
    (timed_words(system).len() >= REMOTE_WORDS).then_some(Track::System)
}

/// The words first: what was said on each track picks the one whose voices
/// are told apart. System audio is heard first and mostly settles it, so its
/// voices are told apart while the microphone's words are still being
/// recognised: neither keeps every core busy alone.
#[cfg_attr(target_os = "windows", allow(dead_code))]
async fn analyze_and_diarize(
    program: &Path,
    models: &Models,
    asr: Asr,
    request: &AnalysisRequest,
    operation: &ProcessingOperation,
) -> (Analysis, Option<Ended>) {
    let heard: Vec<(Track, Heard)> = crate::runtime::blocking(|| {
        request
            .tracks
            .iter()
            .map(|(track, path)| {
                let copy = path.with_file_name(match track {
                    Track::Mic => paths::MIC_HEARD,
                    Track::System => paths::SYSTEM_HEARD,
                });
                (*track, Heard::of(path, copy))
            })
            .collect()
    });
    let (settle, settled) = oneshot::channel();
    let analyzing = async {
        let mut analysis = Analysis::default();
        let mut early = None;
        let mut settle = Some(settle);
        let tracks: Vec<(Track, &Path)> = heard
            .iter()
            .map(|(track, heard)| (*track, heard.path()))
            .collect();
        let ended = run_helper(
            program,
            "analyze",
            models,
            asr,
            &tracks,
            operation,
            |mut message| {
                if let Message::Words { track, words } = &mut message {
                    if let Some((_, heard)) = heard.iter().find(|(heard, _)| heard == track) {
                        heard.put_back(words);
                    }
                }
                // The models are loaded: a helper that misses them has no
                // voices to look for either.
                let listening = matches!(
                    message,
                    Message::Words { .. }
                        | Message::Progress {
                            phase: Phase::Asr,
                            ..
                        }
                );
                analysis.absorb(message);
                if let Some(track) = settled_track(&analysis.words, request).filter(|_| listening) {
                    if let Some(settle) = settle.take() {
                        early = settle.send(track).is_ok().then_some(track);
                    }
                }
            },
        )
        .await;
        (analysis, ended, early)
    };
    let tell_apart = |track| tell_apart(program, models, asr, request, track, operation);
    let mut meanwhile = Box::pin(async {
        match settled.await {
            Ok(track) => Some(tell_apart(track).await),
            Err(_) => None,
        }
    });
    let mut told = None;
    let mut analyzing = Box::pin(analyzing);
    let (mut analysis, ended, early) = loop {
        tokio::select! {
            analyzed = &mut analyzing => break analyzed,
            voices = &mut meanwhile, if told.is_none() => told = Some(voices),
        }
    };
    if ended != Some(Ended::Done) || analysis.models_missing {
        return (analysis, ended);
    }
    let track = diarized_track(&analysis.words, request.by_levels);
    analysis.diarized = Some(track);
    let early = match (early == Some(track), told) {
        (true, Some(voices)) => voices,
        (true, None) => meanwhile.await,
        // Nothing settled the choice early, or a track that could not be
        // heard changed it.
        (false, _) => {
            drop(meanwhile);
            None
        }
    };
    let (mut voices, mut ended) = match early {
        Some(told) => told,
        None => tell_apart(track).await,
    };
    if ended == Some(Ended::Crashed) {
        // Core ML can crash on audio it gets through the next time. One more
        // run, alone, costs a few minutes; none costs every speaker.
        log::warn!("Meeting analysis: telling the voices apart again after a crash");
        (voices, ended) = tell_apart(track).await;
    }
    analysis.turns = voices.turns;
    analysis.models_missing |= voices.models_missing;
    (analysis, ended)
}

/// Who spoke when on `track`: an analysis with its turns only.
#[cfg_attr(target_os = "windows", allow(dead_code))]
async fn tell_apart(
    program: &Path,
    models: &Models,
    asr: Asr,
    request: &AnalysisRequest,
    track: Track,
    operation: &ProcessingOperation,
) -> (Analysis, Option<Ended>) {
    let mut voices = Analysis {
        diarized: Some(track),
        ..Analysis::default()
    };
    let tracks: Vec<(Track, &Path)> = request
        .tracks
        .iter()
        .filter(|(asked, _)| *asked == track)
        .map(|(track, path)| (*track, path.as_path()))
        .collect();
    let ended = run_helper(
        program,
        "diarize",
        models,
        asr,
        &tracks,
        operation,
        |message| voices.absorb(message),
    )
    .await;
    (voices, ended)
}

/// Runs one helper `command` on `tracks`. `None` when the helper cannot be
/// run.
#[cfg_attr(target_os = "windows", allow(dead_code))]
async fn run_helper(
    program: &Path,
    command: &str,
    models: &Models,
    asr: Asr,
    tracks: &[(Track, &Path)],
    operation: &ProcessingOperation,
    on_message: impl FnMut(Message),
) -> Option<Ended> {
    let mut args: Vec<OsString> = vec![
        command.into(),
        "--models-dir".into(),
        models.dir().as_os_str().to_owned(),
        "--asr".into(),
        asr.helper_name().into(),
    ];
    for (track, path) in tracks {
        args.push(format!("--{}", track_arg(*track)).into());
        args.push(path.as_os_str().to_owned());
    }
    helper::run(program, &args, operation, ANALYZE_TIMEOUT, on_message)
        .await
        .inspect_err(|error| log::error!("Cannot run the meetings helper: {error}"))
        .ok()
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn track_arg(track: Track) -> &'static str {
    match track {
        Track::Mic => "mic",
        Track::System => "system",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::protocol::parse_line;

    #[cfg(unix)]
    struct NoHost;

    #[cfg(unix)]
    impl crate::local_models::Host for NoHost {
        fn notify(&self, _: crate::local_models::LocalModelStatus) {}
        fn remember_wanted(&self, _: bool) {}
        fn free_bytes(&self, _: &Path) -> Option<u64> {
            None
        }
        fn prepare(
            &self,
            _: PathBuf,
            _: ProcessingOperation,
        ) -> crate::local_models::PrepareFuture {
            Box::pin(async { crate::local_models::Prepared::Done })
        }
    }

    /// A models folder ready with v3, and a stand-in helper that logs each
    /// run as `<command> <asr>` to `runs`. Asked for v3, it switches the
    /// folder to Ultra, reports the models missing and exits, as the helper
    /// does.
    #[cfg(unix)]
    fn switching_helper(dir: &Path) -> (Arc<Models>, PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("models");
        std::fs::create_dir_all(&path).unwrap();
        let marker = path.join(".murmur-ready");
        std::fs::write(&marker, crate::local_models::manifest::PREVIOUS.ready_id).unwrap();
        let models = Models::new(
            path,
            crate::local_models::manifest::this_mac(),
            AnalysisSupport::Available,
            "http://127.0.0.1:9".to_string(),
            Arc::new(NoHost),
        );
        let log = dir.join("runs");
        let program = dir.join("helper.sh");
        std::fs::write(
            &program,
            format!(
                r#"#!/bin/sh
echo "$1 $5" >> "{log}"
if [ "$5" = v3 ]; then
printf ultra > "{marker}"
echo '{{"type":"error","stage":"load","code":"model_missing","message":"no v3"}}'
exit 1
fi
if [ "$1" = analyze ]; then
echo '{{"type":"words","track":"mic","words":[{{"w":"oui","s":1,"e":1.2}}]}}'
else
echo '{{"type":"diarization","track":"mic","segments":[{{"spk":"A","s":0,"e":2}}]}}'
fi
echo '{{"type":"done"}}'"#,
                log = log.display(),
                marker = marker.display(),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        (models, program, log)
    }

    #[cfg(unix)]
    fn mic_request(dir: &Path) -> AnalysisRequest {
        AnalysisRequest {
            tracks: vec![(Track::Mic, dir.join("mic.wav"))],
            by_levels: Track::Mic,
        }
    }

    /// The switch to Ultra deletes v3 before the helper opens it: the
    /// analysis runs again on Ultra instead of waiting for models that are
    /// not missing.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_analysis_that_lost_v3_to_the_switch_runs_again_on_ultra() {
        let dir = tempfile::tempdir().unwrap();
        let (models, program, log) = switching_helper(dir.path());
        let request = mic_request(dir.path());

        let (analysis, ended, asr) = analyze_on_the_model_in_use(
            &program,
            &models,
            &request,
            &ProcessingOperation::new(crate::OperationId(1)),
        )
        .await;
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "analyze v3\nanalyze ultra\ndiarize ultra\n"
        );
        assert_eq!(ended, Some(Ended::Done));
        assert_eq!(asr, Asr::Current);
        assert!(!analysis.models_missing);
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Separated);
    }

    /// A meeting with both tracks and a stand-in helper that runs `analyze`
    /// or `diarize`, shell code that finds the meeting's folder in `$dir`
    /// and the audio of `--system` and `--mic` in `$system` and `$mic`. Each
    /// run is logged to `runs`.
    #[cfg(unix)]
    struct StandIn {
        dir: tempfile::TempDir,
        models: Arc<Models>,
        request: AnalysisRequest,
    }

    #[cfg(unix)]
    impl StandIn {
        fn new(analyze: &str, diarize: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let (models, program, _) = switching_helper(dir.path());
            std::fs::write(
                program,
                format!(
                    r#"#!/bin/sh
dir="{dir}"
command="$1"
shift 5
system= mic=
while [ $# -gt 0 ]; do
case "$1" in --system) system="$2";; --mic) mic="$2";; esac
shift 2
done
heard() {{ i=0; while [ $i -lt "$2" ]; do printf '{{"w":"mot","s":%s,"e":%s.4}},' $i $i; i=$((i+1)); done | sed 's/,$//;s/^/{{"type":"words","track":"'"$1"'","words":[/;s/$/]}}/'; echo; }}
voices() {{ echo '{{"type":"diarization","track":"'"$1"'","segments":[{{"spk":"A","s":0,"e":2}}]}}'; }}
if [ "$command" = analyze ]; then
echo "analyze" >> "$dir/runs"
{analyze}
else
echo "diarize${{system:+ system}}${{mic:+ mic}}" >> "$dir/runs"
{diarize}
fi
echo '{{"type":"done"}}'"#,
                    dir = dir.path().display(),
                ),
            )
            .unwrap();
            let request = AnalysisRequest {
                tracks: vec![
                    (Track::Mic, dir.path().join("mic.wav")),
                    (Track::System, dir.path().join("system.wav")),
                ],
                by_levels: Track::Mic,
            };
            Self {
                dir,
                models,
                request,
            }
        }

        async fn run(&self) -> (Analysis, Option<Ended>, Vec<String>) {
            let (analysis, ended) = analyze_and_diarize(
                &self.dir.path().join("helper.sh"),
                &self.models,
                Asr::Current,
                &self.request,
                &ProcessingOperation::new(crate::OperationId(1)),
            )
            .await;
            let runs = std::fs::read_to_string(self.dir.path().join("runs")).unwrap();
            (analysis, ended, runs.lines().map(String::from).collect())
        }
    }

    /// The microphone's words only come once the voices have been told
    /// apart: one after the other, the helper would wait for nothing.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_voices_are_told_apart_while_the_microphone_is_still_heard() {
        let helper = StandIn::new(
            r#"heard system 20
i=0; until [ -e "$dir/told" ]; do i=$((i+1)); [ $i -lt 200 ] || exit 1; sleep 0.05; done
heard mic 700"#,
            r#"voices system; : > "$dir/told""#,
        );
        let (analysis, ended, runs) = helper.run().await;
        assert_eq!(ended, Some(Ended::Done));
        assert_eq!(runs, ["analyze", "diarize system"]);
        assert_eq!(analysis.words[&Track::Mic].len(), 700);
        assert_eq!(analysis.diarized, Some(Track::System));
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Separated);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn too_few_words_on_system_audio_wait_for_the_microphones() {
        let helper = StandIn::new(
            r#"heard system 5; sleep 0.3; [ -e "$dir/told" ] && exit 1; heard mic 700"#,
            r#": > "$dir/told"; voices system; voices mic"#,
        );
        let (analysis, ended, runs) = helper.run().await;
        assert_eq!(ended, Some(Ended::Done));
        assert_eq!(runs, ["analyze", "diarize mic"]);
        assert_eq!(analysis.diarized, Some(Track::Mic));
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Separated);
    }

    /// The microphone could not be heard: the levels pick the track, as they
    /// did before the voices were told apart early, and the early run stops.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_choice_made_too_early_is_made_again() {
        let helper = StandIn::new(
            r#"heard system 20
i=0; until [ -e "$dir/started" ]; do i=$((i+1)); [ $i -lt 200 ] || exit 1; sleep 0.05; done
echo '{"type":"error","stage":"asr","code":"io","message":"m"}'"#,
            r#"[ -n "$system" ] && { : > "$dir/started"; exec sleep 30; }; voices mic"#,
        );
        let started = std::time::Instant::now();
        let (analysis, ended, runs) = helper.run().await;
        assert!(started.elapsed() < Duration::from_secs(25));
        assert_eq!(ended, Some(Ended::Done));
        assert_eq!(runs, ["analyze", "diarize system", "diarize mic"]);
        assert_eq!(analysis.diarized, Some(Track::Mic));
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Separated);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_crash_while_telling_the_voices_apart_gets_one_more_run() {
        let hears = "heard system 20; heard mic 700";
        let once = StandIn::new(
            hears,
            r#"[ -e "$dir/crashed" ] || { : > "$dir/crashed"; kill -9 $$; }; voices system"#,
        );
        let (analysis, ended, runs) = once.run().await;
        assert_eq!(ended, Some(Ended::Done));
        assert_eq!(runs, ["analyze", "diarize system", "diarize system"]);
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Separated);

        // One that comes back ends the analysis, with the words kept.
        let always = StandIn::new(hears, "kill -9 $$");
        let (analysis, ended, runs) = always.run().await;
        assert_eq!(ended, Some(Ended::Crashed));
        assert_eq!(runs, ["analyze", "diarize system", "diarize system"]);
        assert_eq!(analysis.words.len(), 2);
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Failed);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_helper_that_crashes_on_the_words_ends_the_analysis() {
        let helper = StandIn::new("heard system 20; sleep 0.2; kill -9 $$", "exec sleep 30");
        let started = std::time::Instant::now();
        let (analysis, ended, _) = helper.run().await;
        assert!(started.elapsed() < Duration::from_secs(25));
        assert_eq!(ended, Some(Ended::Crashed));
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Failed);
    }

    /// System audio with 20 s of dead air between two stretches of 3 s: the
    /// words are recognised on a copy without it, the voices told apart on
    /// the track.
    #[cfg(unix)]
    #[tokio::test]
    async fn words_heard_without_the_dead_air_keep_their_times() {
        let helper = StandIn::new(
            r#"echo "$system $mic" > "$dir/analyzed"
wc -c < "$system" >> "$dir/analyzed"
echo '{"type":"words","track":"system","words":[{"w":"oui","s":1,"e":1.2},{"w":"non","s":5,"e":5.2}]}'
heard mic 1"#,
            r#"echo "$system" >> "$dir/analyzed"; voices system"#,
        );
        let folder = helper.dir.path();
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut track = hound::WavWriter::create(folder.join("system.wav"), spec).unwrap();
        for second in 0..26 {
            let level = if (3..23).contains(&second) { 0 } else { 4_000 };
            for _ in 0..16_000 {
                track.write_sample(level).unwrap();
            }
        }
        track.finalize().unwrap();

        let (analysis, ended, _) = helper.run().await;
        assert_eq!(ended, Some(Ended::Done));
        let system = &analysis.words[&Track::System];
        assert_eq!((system[0].s, system[1].s), (1.0, 24.0));
        let copy = folder.join(paths::SYSTEM_HEARD);
        // Seven seconds are left, and the track without dead air is itself.
        assert_eq!(
            std::fs::read_to_string(folder.join("analyzed"))
                .unwrap()
                .split_whitespace()
                .collect::<Vec<_>>(),
            [
                copy.to_str().unwrap(),
                folder.join("mic.wav").to_str().unwrap(),
                "224044",
                folder.join("system.wav").to_str().unwrap(),
            ]
        );
        assert!(!copy.exists());
    }

    #[test]
    fn only_a_helper_that_stopped_by_itself_on_missing_v3_runs_again() {
        let ends = [
            None,
            Some(Ended::Done),
            Some(Ended::Crashed),
            Some(Ended::Cancelled),
            Some(Ended::TimedOut),
        ];
        for ended in ends {
            for missing in [false, true] {
                for now in [Asr::Previous, Asr::Current] {
                    for cancelled in [false, true] {
                        let expected = [
                            (Some(Ended::Done), true, Asr::Current, false),
                            (Some(Ended::Crashed), true, Asr::Current, false),
                        ]
                        .contains(&(ended, missing, now, cancelled));
                        assert_eq!(
                            runs_again(ended, missing, Asr::Previous, now, cancelled),
                            expected,
                            "{ended:?} missing={missing} now={now:?} cancelled={cancelled}"
                        );
                    }
                }
            }
        }
        assert!(!runs_again(
            Some(Ended::Crashed),
            true,
            Asr::Current,
            Asr::Current,
            false
        ));
    }

    #[test]
    fn helper_messages_fill_the_analysis() {
        let mut analysis = Analysis {
            diarized: Some(Track::System),
            ..Analysis::default()
        };
        for line in [
            r#"{"type":"words","track":"mic","words":[{"w":"oui","s":1,"e":1.2}]}"#,
            r#"{"type":"diarization","track":"mic","segments":[{"spk":"X","s":0,"e":1}]}"#,
            r#"{"type":"error","stage":"diarize","code":"crash","message":"m"}"#,
        ] {
            analysis.absorb(parse_line(line).unwrap());
        }
        assert_eq!(analysis.words[&Track::Mic].len(), 1);
        // Turns of a track that was not asked for are ignored.
        assert_eq!(analysis.turns, None);
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Failed);

        // Silence: nobody to tell apart, so the user may try again.
        analysis.absorb(
            parse_line(r#"{"type":"diarization","track":"system","segments":[]}"#).unwrap(),
        );
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Failed);
        analysis.absorb(
            parse_line(
                r#"{"type":"diarization","track":"system","segments":[{"spk":"X","s":0,"e":1}]}"#,
            )
            .unwrap(),
        );
        assert_eq!(analysis.outcome(), SpeakerAnalysis::Separated);

        let mut missing = Analysis::default();
        missing.absorb(
            parse_line(r#"{"type":"error","stage":"asr","code":"model_missing"}"#).unwrap(),
        );
        assert_eq!(missing.outcome(), SpeakerAnalysis::NoModels);
    }

    #[test]
    fn only_a_finished_analysis_is_reused() {
        let dir = tempfile::tempdir().unwrap();
        let mut analysis = Analysis {
            diarized: Some(Track::System),
            turns: Some(vec![]),
            ..Analysis::default()
        };
        analysis.save(dir.path()).unwrap();
        assert_eq!(Analysis::load(dir.path()), None);
        analysis.complete = true;
        analysis.save(dir.path()).unwrap();
        assert_eq!(Analysis::load(dir.path()), Some(analysis));
        std::fs::write(dir.path().join(ANALYSIS_FILE), "{").unwrap();
        assert_eq!(Analysis::load(dir.path()), None);
    }

    fn heard(text: &str, count: usize) -> Vec<Word> {
        (0..count)
            .map(|i| Word {
                w: text.into(),
                s: i as f64,
                e: i as f64 + 0.5,
            })
            .collect()
    }

    #[test]
    fn the_words_heard_on_system_audio_pick_the_track_whose_voices_are_told_apart() {
        // An hour of presenting, then 45 seconds of remote questions.
        let call = BTreeMap::from([
            (Track::Mic, heard("mot", 7_000)),
            (Track::System, heard("question", 100)),
        ]);
        assert_eq!(diarized_track(&call, Track::Mic), Track::System);
        // A short call where the user stayed muted.
        let muted = BTreeMap::from([(Track::Mic, Vec::new()), (Track::System, heard("oui", 5))]);
        assert_eq!(diarized_track(&muted, Track::Mic), Track::System);
        // A ringtone or a chime in a room: louder than the room, maybe, but
        // next to nothing was said there.
        for system in [Vec::new(), heard("ding", 2), heard("…", 40)] {
            let room = BTreeMap::from([(Track::Mic, heard("mot", 700)), (Track::System, system)]);
            assert_eq!(diarized_track(&room, Track::System), Track::Mic);
        }
        // A track that was not heard leaves the choice to the levels.
        let system_only = BTreeMap::from([(Track::System, heard("ding", 2))]);
        assert_eq!(diarized_track(&system_only, Track::System), Track::System);
        assert_eq!(diarized_track(&BTreeMap::new(), Track::Mic), Track::Mic);
    }
}
