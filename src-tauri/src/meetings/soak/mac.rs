use super::*;
#[cfg(target_os = "macos")]
use crate::meetings::align::dp::{align, Step};
#[cfg(target_os = "macos")]
use crate::meetings::align::TimedWord;
#[cfg(target_os = "macos")]
use crate::meetings::dead_air::Heard;
#[cfg(target_os = "macos")]
use crate::meetings::protocol::{timed_words, Message, Word};
#[cfg(target_os = "macos")]
use std::ffi::OsString;

// ---- The three-hour soak ----

/// The voices of the dialogue: A is the user, B the remote side.
#[cfg(target_os = "macos")]
pub(super) const VOICE_A: &str = "Thomas";

#[cfg(target_os = "macos")]
pub(super) const VOICE_B: &str = "Amélie";

/// Says the dialogue into `dir`, unless it is there already. `say` writes
/// to files only: nothing plays.
#[cfg(target_os = "macos")]
pub(super) fn say_dialogue(dir: &Path) {
    if dir.join(MIC_TRACK).is_file() && dir.join(SYSTEM_TRACK).is_file() {
        return;
    }
    let turns: Vec<(bool, Vec<f32>)> = said_lines()
        .into_iter()
        .map(|((remote, _), clip)| (remote, clip))
        .collect();
    write_dialogue(dir, &turns);
}

/// Each line of the dialogue, said three times at different rates, with
/// its audio.
#[cfg(target_os = "macos")]
pub(super) fn said_lines() -> Vec<((bool, &'static str), Vec<f32>)> {
    let clips = tempfile::tempdir().unwrap();
    let mut said = Vec::new();
    for (round, rate) in [175, 195, 215].into_iter().enumerate() {
        for (index, &(remote, line)) in LINES.iter().enumerate() {
            let clip = clips.path().join(format!("{round}-{index}.wav"));
            let status = Command::new("say")
                .args(["-v", if remote { VOICE_B } else { VOICE_A }])
                .args(["-r", &rate.to_string(), "-o"])
                .arg(&clip)
                .args(["--file-format=WAVE", "--data-format=LEF32@16000", line])
                .status()
                .unwrap();
            assert!(status.success(), "say failed: {status}");
            said.push(((remote, line), read_wav(&clip)));
        }
    }
    said
}

/// The analysis stage's time, read from the timings line.
#[cfg(target_os = "macos")]
pub(super) fn stage_seconds(processed: &Processed, stage: &str) -> Option<f64> {
    let line = processed
        .log
        .iter()
        .find(|line| line.contains("timings:"))?;
    let (_, after) = line.split_once(&format!("{stage} "))?;
    after.split_once(" s")?.0.parse().ok()
}

#[cfg(target_os = "macos")]
pub(super) fn echo_removals(processed: &Processed) -> usize {
    processed
        .log
        .iter()
        .filter_map(|line| {
            let (_, after) = line.split_once("Removed ")?;
            after.split_once(" echo")?.0.parse::<usize>().ok()
        })
        .sum()
}

#[cfg(target_os = "macos")]
pub(super) fn sh(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

#[cfg(target_os = "macos")]
pub(super) fn gib(bytes: u64) -> String {
    format!("{:.2} GiB", bytes as f64 / GIB as f64)
}

#[cfg(target_os = "macos")]
pub(super) fn minutes(ms: u64) -> String {
    format!(
        "{}:{:02}:{:02}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60
    )
}

/// One check of the report, and whether it passed.
#[cfg(target_os = "macos")]
pub(super) struct Check {
    pub(super) what: String,
    pub(super) passed: bool,
}

#[cfg(target_os = "macos")]
pub(super) fn check(what: impl Into<String>, passed: bool) -> Check {
    Check {
        what: what.into(),
        passed,
    }
}

// ---- Echoes without the on-device models ----

/// Codex as a script: each piece is answered with the lines said in it, the
/// echoes the microphone heard included, found by where its audio sits in
/// the track.
#[cfg(target_os = "macos")]
pub(super) struct ScriptedCodex {
    pub(super) tracks: Vec<ScriptedTrack>,
}

#[cfg(target_os = "macos")]
pub(super) struct ScriptedTrack {
    pub(super) samples: Vec<f32>,
    /// Where each line said on the track starts, in samples.
    pub(super) lines: Vec<(usize, &'static str)>,
}

#[cfg(target_os = "macos")]
impl ScriptedCodex {
    pub(super) fn answer(&self, piece: &[f32]) -> String {
        let Some(first) = piece.iter().position(|sample| *sample != 0.0) else {
            return String::new();
        };
        let probe = &piece[first..(first + 256).min(piece.len())];
        for ScriptedTrack { samples, lines } in &self.tracks {
            if let Some(at) = samples
                .windows(probe.len())
                .position(|window| window == probe)
            {
                let start = at - first;
                return lines
                    .iter()
                    .filter(|(line_at, _)| (start..start + piece.len()).contains(line_at))
                    .map(|(_, line)| *line)
                    .collect::<Vec<_>>()
                    .join(" ");
            }
        }
        panic!("a piece is in neither track");
    }
}

#[cfg(target_os = "macos")]
impl Transcriber for ScriptedCodex {
    fn transcribe<'a>(
        &'a self,
        samples: &'a [f32],
        _: Option<&'a str>,
        _: &'a ProcessingOperation,
    ) -> TranscribeFuture<'a> {
        let text = self.answer(samples);
        Box::pin(async move { Ok(text) })
    }
}

/// How often the words of `line` come in a row in `keys`, a run of word
/// keys with a space on either side.
#[cfg(target_os = "macos")]
pub(super) fn said_in(keys: &str, line: &str) -> usize {
    let line: Vec<String> = tokenize(line)
        .into_iter()
        .map(|token| token.key)
        .filter(|key| !key.is_empty())
        .collect();
    keys.matches(&format!(" {} ", line.join(" "))).count()
}

/// The length of the dialogue's microphone track.
#[cfg(target_os = "macos")]
pub(super) fn track_ms_in(dialogue: &Path) -> u64 {
    let reader = hound::WavReader::open(dialogue.join(MIC_TRACK)).unwrap();
    u64::from(reader.duration()) * 1000 / u64::from(RATE)
}

#[cfg(target_os = "macos")]
pub(super) fn dirs_home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME is set"))
}

// ---- The words without the dead air ----

/// Where the models are: `MURMUR_SOAK_MODELS`, or Murmur's own folder.
#[cfg(target_os = "macos")]
pub(super) fn models_dir() -> PathBuf {
    std::env::var_os("MURMUR_SOAK_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs_home().join("Library/Application Support/com.dailyxplorer.murmur/meetings/models")
        })
}

/// The meetings helper `build.rs` made.
#[cfg(target_os = "macos")]
pub(super) fn built_helper() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join(format!(
            "{}-{}-apple-darwin",
            helper::HELPER_NAME,
            std::env::consts::ARCH
        ))
}

/// The words the helper hears on a track of system audio, and the seconds
/// it took.
#[cfg(target_os = "macos")]
fn heard_on(track: &Path) -> (Vec<Word>, f64) {
    let args: Vec<OsString> = vec![
        "analyze".into(),
        "--models-dir".into(),
        models_dir().into(),
        "--asr".into(),
        "ultra".into(),
        "--system".into(),
        track.into(),
    ];
    let mut heard = Vec::new();
    let started = Instant::now();
    let ended = tauri::async_runtime::block_on(helper::run(
        &built_helper(),
        &args,
        &ProcessingOperation::new(OperationId(1)),
        Duration::from_secs(600),
        |message| match message {
            Message::Words { words, .. } => heard = words,
            Message::Error { message, .. } => panic!("the helper failed: {message}"),
            _ => {}
        },
    ))
    .unwrap();
    assert_eq!(ended, helper::Ended::Done);
    (heard, started.elapsed().as_secs_f64())
}

/// How `heard` differs from `said`: the words missed, added or changed, and
/// how far apart the times of the same words are, in ms, sorted.
#[cfg(target_os = "macos")]
fn compared(said: &[TimedWord], heard: &[TimedWord]) -> (usize, Vec<u64>) {
    let keys = |words: &'_ [TimedWord]| -> Vec<String> {
        words.iter().map(|word| word.key.clone()).collect()
    };
    let (said_keys, heard_keys) = (keys(said), keys(heard));
    let steps = align(
        &said_keys.iter().map(String::as_str).collect::<Vec<_>>(),
        &heard_keys.iter().map(String::as_str).collect::<Vec<_>>(),
    )
    .expect("ten minutes of words can be aligned");
    let mut errors = 0;
    let mut apart = Vec::new();
    for step in steps {
        match step {
            Step::Pair(a, b) if said_keys[a] == heard_keys[b] => {
                apart.push(said[a].start_ms.abs_diff(heard[b].start_ms));
            }
            _ => errors += 1,
        }
    }
    apart.sort_unstable();
    (errors, apart)
}

/// The analysis leaves a track's dead air out of what the models listen to:
/// they must hear what was said as well as on the whole track, and give the
/// words the same times.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "runs the models twice on the dialogue `say` makes (nothing plays): about a minute"]
fn words_heard_without_the_dead_air() {
    let work = tempfile::tempdir().unwrap();
    let lines = said_lines();
    let said: Vec<TimedWord> = lines
        .iter()
        .filter(|((remote, _), _)| *remote)
        .flat_map(|((_, line), _)| tokenize(line))
        .filter(|token| !token.key.is_empty())
        .map(|token| TimedWord {
            key: token.key,
            start_ms: 0,
            end_ms: 0,
        })
        .collect();
    let turns: Vec<(bool, Vec<f32>)> = lines
        .into_iter()
        .map(|((remote, _), clip)| (remote, clip))
        .collect();
    write_dialogue(work.path(), &turns);
    let track = work.path().join(SYSTEM_TRACK);

    let (whole, whole_seconds) = heard_on(&track);
    let copy = Heard::of(&track, work.path().join(paths::SYSTEM_HEARD));
    let left = std::fs::metadata(copy.path()).unwrap().len() as f64
        / std::fs::metadata(&track).unwrap().len() as f64;
    let (mut cut, cut_seconds) = heard_on(copy.path());
    copy.put_back(&mut cut);

    let (whole, cut) = (timed_words(&whole), timed_words(&cut));
    let (whole_errors, _) = compared(&said, &whole);
    let (cut_errors, _) = compared(&said, &cut);
    let (differ, apart) = compared(&whole, &cut);
    let at = |percent: usize| apart[(apart.len() - 1) * percent / 100];
    // The model ends some words before a pause where the next one starts.
    let stretched = |words: &[TimedWord]| {
        words
            .iter()
            .filter(|word| word.end_ms - word.start_ms > 1_500)
            .count()
    };
    println!(
        "{} words said. The whole track: {whole_errors} errors in {whole_seconds:.1} s. \
         Without its dead air ({:.0} % left): {cut_errors} errors in {cut_seconds:.1} s. \
         Between the two: {differ} words differ; the times of the same words are \
         {} ms apart at the median, {} at 95 %, {} at most. Words over 1.5 s \
         long: {} on the whole track, {} without its dead air.",
        said.len(),
        left * 100.0,
        at(50),
        at(95),
        at(100),
        stretched(&whole),
        stretched(&cut),
    );
    assert!(left < 0.7, "the track has little dead air");
    assert!(
        cut_errors <= whole_errors + said.len() / 100,
        "the words are heard less well"
    );
    assert!(at(95) <= 200, "the words moved");
    assert!(
        stretched(&cut) <= stretched(&whole),
        "words stretch over the pauses"
    );
}
