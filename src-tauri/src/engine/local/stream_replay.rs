//! Measures what transcribing a long dictation while it is recorded saves:
//! the time from the key's release to the text, with and without the pieces
//! (`stream`), on the real model, and how far the two texts differ. Each
//! clip is played into the stream at the speed of speech.
//!
//! `MURMUR_REAL_MODELS=<dir> MURMUR_REAL_STREAM=<wav>,<wav> cargo test --lib
//! engine::local::stream_replay -- --ignored --nocapture`
//!
//! The clips are 16 kHz mono; `<name>.txt` beside one holds its words.
//! `MURMUR_REAL_STREAM_SPEED` plays them faster (2 is twice as fast).

use super::real_engine::{runtime, word_error_rate, words};
use super::session::Session;
use super::stream::{Key, LocalStream};
use super::{LocalEngine, MAX_PIECE};
use crate::{OperationId, ProcessingOperation};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Room noise at about -66 dBFS, as a laptop microphone hears a quiet room:
/// synthetic clips are digital silence between words.
fn with_room_noise(samples: &mut [f32]) {
    let mut state = 7u32;
    for sample in samples {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample += ((state >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * 0.0008;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the models and recorded speech: see the module's doc"]
async fn stream_replay() {
    let models = PathBuf::from(std::env::var("MURMUR_REAL_MODELS").expect("MURMUR_REAL_MODELS"));
    let clips = std::env::var("MURMUR_REAL_STREAM").expect("MURMUR_REAL_STREAM");
    let speed: f64 = std::env::var("MURMUR_REAL_STREAM_SPEED")
        .ok()
        .and_then(|speed| speed.parse().ok())
        .unwrap_or(1.0);
    let scratch = tempfile::tempdir().unwrap();
    let engine = Arc::new(LocalEngine {
        session: Session::new(runtime(&models, scratch.path()), Box::new(|| false)),
        max_piece: MAX_PIECE,
    });
    engine.session.warm().await.unwrap();
    let operation = ProcessingOperation::new(OperationId(1));
    let terms = super::boost::BoostTerms::EMPTY;
    println!("| clip | audio | release to text, whole clip | release to text, with the pieces | WER whole | WER pieces | WER pieces vs whole |");
    println!("|---|---|---|---|---|---|---|");
    for clip in clips.split(',') {
        let path = PathBuf::from(clip);
        let mut audio = crate::audio_toolkit::read_wav_samples(&path).unwrap();
        with_room_noise(&mut audio);
        let seconds = audio.len() as f64 / 16_000.0;

        let mut whole_ms = Vec::new();
        let mut whole = String::new();
        for _ in 0..3 {
            let started = Instant::now();
            whole = engine
                .transcribe(&audio, &terms, None, &operation)
                .await
                .unwrap();
            whole_ms.push(started.elapsed().as_millis());
        }

        let (mut stream, mut tap) = LocalStream::new();
        stream.open(
            Arc::clone(&engine),
            Box::new(|| Some(Key::new("auto", super::boost::BoostTerms::EMPTY))),
        );
        // 100 ms blocks at the speed of speech.
        let started = Instant::now();
        for (index, block) in audio.chunks(1_600).enumerate() {
            let due = Duration::from_secs_f64((index + 1) as f64 * 0.1 / speed);
            if let Some(wait) = due.checked_sub(started.elapsed()) {
                tokio::time::sleep(wait).await;
            }
            tap(block);
        }
        drop(tap);
        let released = Instant::now();
        let streamed = engine
            .transcribe_streamed(&audio, &terms, None, &operation, Some(stream))
            .await
            .unwrap();
        let streamed_ms = released.elapsed().as_millis();

        let reference = std::fs::read_to_string(path.with_extension("txt"))
            .map(|text| words(&text))
            .ok();
        let rate = |text: &str| {
            reference.as_ref().map_or("-".to_string(), |reference| {
                format!("{:.3}", word_error_rate(reference, &words(text)))
            })
        };
        println!(
            "| {} | {seconds:.0} s | {whole_ms:?} ms | {streamed_ms} ms | {} | {} | {:.3} |",
            path.file_stem().unwrap().to_string_lossy(),
            rate(&whole),
            rate(&streamed),
            word_error_rate(&words(&whole), &words(&streamed)),
        );
        if std::env::var_os("MURMUR_REAL_STREAM_TEXT").is_some() {
            println!("whole:    {whole}\nstreamed: {streamed}");
        }
    }
}
