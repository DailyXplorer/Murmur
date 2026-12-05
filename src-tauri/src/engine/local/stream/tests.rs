use super::*;
use crate::audio_toolkit::pauses::split_at_pauses;
use crate::engine::local::session::{BoxFuture, Heard, Loaded, Runtime};
use crate::engine::local::SAMPLES_PER_SECOND;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

const MAX: usize = 10 * SAMPLES_PER_SECOND;

/// Answers each request with its length in samples, and keeps the lengths.
/// Fails the first request when `fail_once` is set.
#[derive(Clone, Default)]
struct Lengths {
    seen: Arc<Mutex<Vec<usize>>>,
    fail_once: Arc<AtomicBool>,
}

impl Runtime for Lengths {
    fn load(&self) -> BoxFuture<'static, anyhow::Result<Box<dyn Loaded>>> {
        let model = self.clone();
        Box::pin(async move { Ok(Box::new(model) as Box<dyn Loaded>) })
    }
}

impl Loaded for Lengths {
    fn transcribe<'a>(
        &'a mut self,
        samples: &'a [f32],
        _: &'a BoostTerms,
        _: Option<&'a str>,
    ) -> BoxFuture<'a, anyhow::Result<Heard>> {
        self.seen.lock().unwrap().push(samples.len());
        let failed = self.fail_once.swap(false, SeqCst);
        let text = format!("{}", samples.len());
        Box::pin(async move {
            if failed {
                anyhow::bail!("the model failed");
            }
            Ok(Heard {
                text,
                words: Vec::new(),
            })
        })
    }
}

fn test_engine() -> (Arc<LocalEngine>, Lengths) {
    let runtime = Lengths::default();
    let engine = LocalEngine::new(Box::new(runtime.clone()), MAX, Box::new(|| false));
    (Arc::new(engine), runtime)
}

/// Speech at syllable rhythm over room noise: 2.5 s of talk, then a pause of
/// `pause_ms`, again and again for `seconds`.
fn dictation(seconds: usize, pause_ms: usize) -> Vec<f32> {
    let period = SAMPLES_PER_SECOND * 5 / 2 + pause_ms * SAMPLES_PER_SECOND / 1_000;
    let syllable = SAMPLES_PER_SECOND * 60 / 1_000;
    (0..seconds * SAMPLES_PER_SECOND)
        .map(|i| {
            let tone = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16_000.0).sin();
            let level = if i % period >= SAMPLES_PER_SECOND * 5 / 2 {
                0.001
            } else if i % syllable < syllable * 2 / 3 {
                0.1
            } else {
                0.0316
            };
            level * tone
        })
        .collect()
}

fn auto() -> KeySource {
    Box::new(|| Some(Key::new("auto", BoostTerms::EMPTY)))
}

/// Records `audio` into an open stream, as the recorder's tap hears it, and
/// ends the recording.
fn record(engine: &Arc<LocalEngine>, audio: &[f32], key: KeySource) -> LocalStream {
    let (mut stream, mut tap) = LocalStream::new();
    stream.open(Arc::clone(engine), key);
    for block in audio.chunks(170) {
        tap(block);
    }
    stream
}

fn operation() -> ProcessingOperation {
    ProcessingOperation::new(OperationId(1))
}

#[test]
fn the_cutter_cuts_where_the_whole_clip_is_cut() {
    let audio = dictation(47, 500);
    let whole = split_at_pauses(&audio, MAX);
    assert!(whole.len() >= 5, "{whole:?}");
    let mut cutter = Cutter::new(MAX);
    let mut cuts = Vec::new();
    for block in audio.chunks(170) {
        cutter.push(block);
        while let Some(cut) = cutter.next() {
            assert_eq!(cut.samples, audio[cut.range.clone()]);
            assert!(holds_speech(&cut.speech));
            cuts.push(cut.range);
        }
    }
    // The last piece is the tail, which only the stop closes.
    assert_eq!(cuts, whole[..whole.len() - 1]);
}

#[tokio::test]
async fn the_recording_is_transcribed_as_it_goes_and_the_release_hears_the_tail() {
    let audio = dictation(47, 500);
    let (batch, batch_runtime) = test_engine();
    let expected = batch
        .transcribe(&audio, BoostTerms::empty(), None, &operation())
        .await
        .unwrap();
    let asked = batch_runtime.seen.lock().unwrap().clone();

    let (engine, runtime) = test_engine();
    let stream = record(&engine, &audio, auto());
    let done = stream.finish(&operation()).await.unwrap();
    let transcribed: Vec<usize> = done.pieces.iter().map(|piece| piece.range.len()).collect();
    assert_eq!(transcribed, asked[..asked.len() - 1]);
    assert!(done.pieces.iter().all(|piece| piece.text.is_some()));
    assert_eq!(*runtime.seen.lock().unwrap(), transcribed);

    let (engine, runtime) = test_engine();
    let stream = record(&engine, &audio, auto());
    let text = engine
        .transcribe_streamed(
            &audio,
            BoostTerms::empty(),
            None,
            &operation(),
            Some(stream),
        )
        .await
        .unwrap();
    assert_eq!(text, expected);
    assert_eq!(
        *runtime.seen.lock().unwrap(),
        asked,
        "a piece was heard twice"
    );
}

#[tokio::test]
async fn a_short_dictation_is_never_cut() {
    let audio = dictation(8, 500);
    let (engine, runtime) = test_engine();
    let stream = record(&engine, &audio, auto());
    let text = engine
        .transcribe_streamed(
            &audio,
            BoostTerms::empty(),
            None,
            &operation(),
            Some(stream),
        )
        .await
        .unwrap();
    assert_eq!(text, audio.len().to_string());
    assert_eq!(*runtime.seen.lock().unwrap(), [audio.len()]);
}

#[tokio::test]
async fn pieces_heard_in_another_language_are_heard_again() {
    let audio = dictation(47, 500);
    let (engine, runtime) = test_engine();
    let stream = record(
        &engine,
        &audio,
        Box::new(|| Some(Key::new("fr", BoostTerms::EMPTY))),
    );
    let text = engine
        .transcribe_streamed(
            &audio,
            BoostTerms::empty(),
            None,
            &operation(),
            Some(stream),
        )
        .await
        .unwrap();
    let seen = runtime.seen.lock().unwrap().clone();
    let pieces = split_at_pauses(&audio, MAX).len();
    assert_eq!(seen.len(), 2 * pieces - 1, "{seen:?}");
    assert_eq!(text.split(' ').count(), pieces);
}

#[tokio::test]
async fn pieces_cut_before_the_window_was_read_are_heard_at_the_release() {
    let audio = dictation(47, 500);
    let (engine, runtime) = test_engine();
    let asked = Arc::new(AtomicBool::new(false));
    let first = Arc::clone(&asked);
    // The window is read by the second piece.
    let key: KeySource = Box::new(move || {
        first
            .swap(true, SeqCst)
            .then(|| Key::new("auto", BoostTerms::EMPTY))
    });
    let stream = record(&engine, &audio, key);
    let text = engine
        .transcribe_streamed(
            &audio,
            BoostTerms::empty(),
            None,
            &operation(),
            Some(stream),
        )
        .await
        .unwrap();
    let pieces = split_at_pauses(&audio, MAX);
    assert_eq!(runtime.seen.lock().unwrap().len(), pieces.len());
    assert_eq!(text.split(' ').count(), pieces.len());
}

#[tokio::test]
async fn a_piece_the_model_failed_while_recording_is_heard_at_the_release() {
    let audio = dictation(47, 500);
    let (engine, runtime) = test_engine();
    runtime.fail_once.store(true, SeqCst);
    let stream = record(&engine, &audio, auto());
    let text = engine
        .transcribe_streamed(
            &audio,
            BoostTerms::empty(),
            None,
            &operation(),
            Some(stream),
        )
        .await
        .unwrap();
    let pieces = split_at_pauses(&audio, MAX);
    let lengths: Vec<String> = pieces.iter().map(|piece| piece.len().to_string()).collect();
    assert_eq!(text, lengths.join(" "));
    // The failure stops the stream: the release hears every piece.
    assert_eq!(runtime.seen.lock().unwrap().len(), pieces.len() + 1);
}

#[tokio::test]
async fn a_cancelled_dictation_throws_its_pieces_away() {
    let audio = dictation(47, 500);
    let (engine, runtime) = test_engine();
    let (mut stream, mut tap) = LocalStream::new();
    stream.open(Arc::clone(&engine), auto());
    drop(stream);
    for block in audio.chunks(170) {
        tap(block);
    }
    drop(tap);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(runtime.seen.lock().unwrap().is_empty());

    // A release cancelled while it waits for the pieces gives up.
    let stream = record(&engine, &audio, auto());
    let cancelled = operation();
    cancelled.cancel();
    assert!(engine
        .transcribe_streamed(&audio, BoostTerms::empty(), None, &cancelled, Some(stream))
        .await
        .is_err());
}

#[tokio::test]
async fn quiet_pieces_the_whole_clip_finds_silent_are_left_out() {
    // Speech, then 20 s of room noise only: the stream cuts that noise into
    // pieces, which never reach the model.
    let mut audio = dictation(12, 500);
    audio.extend(
        (0..20 * SAMPLES_PER_SECOND)
            .map(|i| 0.001 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16_000.0).sin()),
    );
    let (engine, runtime) = test_engine();
    let stream = record(&engine, &audio, auto());
    engine
        .transcribe_streamed(
            &audio,
            BoostTerms::empty(),
            None,
            &operation(),
            Some(stream),
        )
        .await
        .unwrap();
    let seen = runtime.seen.lock().unwrap().clone();
    let speech: Vec<usize> = crate::audio_toolkit::pauses::speech_pieces(&audio, MAX)
        .iter()
        .map(|piece| piece.len())
        .collect();
    assert_eq!(seen, speech);
    assert!(split_at_pauses(&audio, MAX).len() > speech.len());
}

#[test]
fn a_new_recording_or_a_cancel_drops_the_parked_stream() {
    let tap = listen(Box::new(|_: &[f32]| {}));
    assert!(take().is_some());
    assert!(take().is_none());
    drop(tap);
    let _tap = listen(Box::new(|_: &[f32]| {}));
    abort_parked();
    assert!(take().is_none());
}
