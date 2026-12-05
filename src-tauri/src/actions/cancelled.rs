//! What a cancelled dictation keeps for Restore, and the padding of a short
//! capture that tells the real length apart.

use crate::audio_toolkit::constants::TARGET_SAMPLE_RATE;
use crate::managers::transcription::Transcript;
use crate::overlay::DictationEpoch;
use crate::recently_cancelled;
use std::sync::Arc;
use tauri::AppHandle;

/// The engine needs more than a second of audio, so a shorter capture is
/// padded with silence to 1.25 s. Returns the length captured: a cancel keeps
/// only that, so the 1 s minimum for Restore reads the real dictation.
pub(super) fn pad_short_capture(mut samples: Vec<f32>) -> (Vec<f32>, usize) {
    let captured = samples.len();
    let second = TARGET_SAMPLE_RATE as usize;
    if captured > 0 && captured < second {
        samples.resize(second * 5 / 4, 0.0);
    }
    (samples, captured)
}

/// The audio a cancel keeps: what was captured, without the padding.
pub(super) fn captured_audio(samples: Arc<Vec<f32>>, captured: usize) -> Vec<f32> {
    let mut samples = Arc::try_unwrap(samples).unwrap_or_else(|shared| shared.to_vec());
    samples.truncate(captured);
    samples
}

/// Keeps the audio of a dictation cancelled before its paste, for Restore.
/// `shown` is the overlay epoch of that dictation.
pub(super) fn keep_cancelled(
    app: &AppHandle,
    samples: Arc<Vec<f32>>,
    captured: usize,
    transcript: Option<Transcript>,
    raw: bool,
    shown: DictationEpoch,
) {
    recently_cancelled::keep(
        app,
        captured_audio(samples, captured),
        transcript,
        raw,
        shown,
    );
}
