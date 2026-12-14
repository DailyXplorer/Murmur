//! Transcribes a long local dictation while it is recorded. The recorder's
//! tap hands every frame to a worker, which cuts the audio where
//! `split_at_pauses` would cut the whole clip (the best pause before one
//! pass's length, judged by the noise floor of the audio so far) and
//! transcribes each piece as soon as its cut is known. When the key is
//! released only the audio after the last cut is left to transcribe, one
//! piece at most. A dictation shorter than one piece is never cut, so it runs
//! as before. The pieces are used only when the release's language, terms and
//! level are the ones they were transcribed with; otherwise the whole clip is
//! transcribed again, as without a stream. A cancel throws the pieces away.

use super::boost::BoostTerms;
use super::LocalEngine;
use crate::audio_toolkit::gain::{frame_levels, FRAME};
use crate::audio_toolkit::pauses::{holds_speech, next_cut, speech_frames_of};
use crate::audio_toolkit::FrameTap;
use crate::{OperationId, ProcessingOperation};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

/// What every piece of a dictation is transcribed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// `None` is "auto": the model detects the language.
    pub language: Option<String>,
    pub terms: BoostTerms,
}

impl Key {
    /// `language` is the dictation's, "auto" included.
    pub fn new(language: &str, terms: BoostTerms) -> Self {
        Self {
            language: (language != "auto").then(|| language.to_string()),
            terms,
        }
    }
}

/// Tells the worker what to transcribe with, `None` while it is not known
/// yet (the frontmost window is still being read).
pub type KeySource = Box<dyn Fn() -> Option<Key> + Send>;

/// One piece cut while recording: `text` is `None` when it was not
/// transcribed (no speech heard so far, no key yet, or the model failed).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Piece {
    pub(super) range: Range<usize>,
    pub(super) text: Option<String>,
}

/// What the worker did by the end of the recording: pieces from the first
/// sample on, each starting where the one before ended.
#[derive(Debug, Default)]
pub(super) struct Done {
    pub(super) key: Option<Key>,
    pub(super) pieces: Vec<Piece>,
}

/// The stream of one dictation.
pub struct LocalStream {
    state: State,
    // Retain the recording's recognizer even after the last frame, until
    // the final transcription has taken its own guard or the user cancels.
    recognizer: Option<tokio::sync::OwnedRwLockReadGuard<()>>,
    /// Cancelled when the stream is dropped: the piece running stops.
    worker: ProcessingOperation,
}

enum State {
    /// The frames wait until the engine is known to be local.
    Waiting(UnboundedReceiver<Vec<f32>>),
    Running(tauri::async_runtime::JoinHandle<Done>),
    Finished,
}

impl Drop for LocalStream {
    fn drop(&mut self) {
        self.worker.cancel();
    }
}

impl LocalStream {
    /// A stream, and the tap that feeds it.
    pub fn new() -> (Self, FrameTap) {
        let (sender, frames) = unbounded_channel();
        let tap: FrameTap = Box::new(move |frame: &[f32]| {
            if !sender.is_closed() {
                let _ = sender.send(frame.to_vec());
            }
        });
        let stream = Self {
            state: State::Waiting(frames),
            recognizer: None,
            worker: ProcessingOperation::new(OperationId(0)),
        };
        (stream, tap)
    }

    /// Starts transcribing pieces with `engine`. Only the first call starts.
    pub fn open(&mut self, engine: Arc<LocalEngine>, key: KeySource) {
        if let State::Waiting(frames) = std::mem::replace(&mut self.state, State::Finished) {
            let operation = self.worker.clone();
            self.state = State::Running(tauri::async_runtime::spawn(work(
                engine, frames, key, operation,
            )));
        }
    }

    /// What the worker transcribed, once the recording ended and the piece
    /// running, if any, is done. `None` when it never ran or `operation` was
    /// cancelled meanwhile.
    pub(super) async fn finish(mut self, operation: &ProcessingOperation) -> Option<Done> {
        let State::Running(task) = std::mem::replace(&mut self.state, State::Finished) else {
            return None;
        };
        tokio::select! {
            biased;
            () = operation.cancelled() => None,
            done = task => done.ok(),
        }
    }
}

/// Cuts a recording as it arrives where `split_at_pauses` would. Keeps the
/// level of every frame and the samples since the last cut.
pub(super) struct Cutter {
    max_len: usize,
    /// The first sample `samples` holds: the last cut.
    offset: usize,
    samples: Vec<f32>,
    levels: Vec<f32>,
}

/// A piece the cutter closed, with which of its frames are speech by the
/// audio so far (empty when none is).
pub(super) struct Cut {
    pub(super) range: Range<usize>,
    pub(super) samples: Vec<f32>,
    pub(super) speech: Vec<bool>,
}

impl Cutter {
    pub(super) fn new(max_len: usize) -> Self {
        Self {
            max_len,
            offset: 0,
            samples: Vec::new(),
            levels: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, frame: &[f32]) {
        self.samples.extend_from_slice(frame);
        let complete = (self.offset + self.samples.len()) / FRAME;
        while self.levels.len() < complete {
            let at = self.levels.len() * FRAME - self.offset;
            self.levels
                .extend(frame_levels(&self.samples[at..at + FRAME]));
        }
    }

    /// The next piece, once the audio reaches past its longest length.
    pub(super) fn next(&mut self) -> Option<Cut> {
        let len = self.offset + self.samples.len();
        let cut = next_cut(&self.levels, len, self.offset, self.max_len)?;
        let range = self.offset..cut;
        let speech = speech_frames_of(&self.levels);
        let speech = speech
            .get(range.start / FRAME..cut / FRAME)
            .map(<[bool]>::to_vec)
            .unwrap_or_default();
        let samples = self.samples.drain(..cut - self.offset).collect();
        self.offset = cut;
        Some(Cut {
            range,
            samples,
            speech,
        })
    }
}

/// Cuts and transcribes pieces until the recording ends. The first piece
/// with speech asks for the key, and every later one uses it.
async fn work(
    engine: Arc<LocalEngine>,
    mut frames: UnboundedReceiver<Vec<f32>>,
    key: KeySource,
    operation: ProcessingOperation,
) -> Done {
    let _dictation = engine.session.dictation();
    let mut cutter = Cutter::new(engine.max_piece);
    let mut done = Done::default();
    let mut failed = false;
    while let Some(frame) = frames.recv().await {
        cutter.push(&frame);
        while let Some(cut) = cutter.next() {
            let mut text = None;
            if !failed && !operation.is_cancelled() && holds_speech(&cut.speech) {
                if done.key.is_none() {
                    done.key = key();
                }
                if let Some(key) = &done.key {
                    match engine
                        .piece(
                            &cut.samples,
                            &cut.speech,
                            &key.terms,
                            key.language.as_deref(),
                            &operation,
                        )
                        .await
                    {
                        Ok(heard) => text = Some(heard),
                        Err(error) => {
                            if !operation.is_cancelled() {
                                log::warn!("Cannot transcribe a piece while recording: {error:#}");
                            }
                            failed = true;
                        }
                    }
                }
            }
            done.pieces.push(Piece {
                range: cut.range,
                text,
            });
        }
    }
    done
}

/// What the release reuses of `done`: its pieces when they were
/// transcribed with `key` and lie within the `len` samples transcribed.
pub(super) fn usable(done: Option<Done>, key: &Key, len: usize) -> Vec<Piece> {
    let Some(done) = done else {
        return Vec::new();
    };
    if done.pieces.iter().all(|piece| piece.text.is_none()) {
        return Vec::new();
    }
    if done.key.as_ref() != Some(key) {
        log::info!("Pieces transcribed while recording not used: the language or terms changed");
        return Vec::new();
    }
    let mut pieces = done.pieces;
    pieces.retain(|piece| piece.range.end <= len);
    pieces
}

/// The stream of the dictation being recorded, between its start and its
/// stop. One dictation records at a time.
static PARKED: Mutex<Option<LocalStream>> = Mutex::new(None);

fn parked() -> std::sync::MutexGuard<'static, Option<LocalStream>> {
    PARKED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Adds the stream of the recording that starts to `tap`, and keeps it
/// until the stop. A stream still here from an earlier dictation is dropped.
pub fn listen(mut tap: FrameTap) -> FrameTap {
    let (stream, mut local) = LocalStream::new();
    let earlier = parked().replace(stream);
    drop(earlier);
    Box::new(move |frame: &[f32]| {
        tap(frame);
        local(frame);
    })
}

/// Starts the parked stream: this dictation goes to `engine`.
pub fn open_parked(
    engine: Arc<LocalEngine>,
    key: KeySource,
    recognizer: tokio::sync::OwnedRwLockReadGuard<()>,
) {
    if let Some(stream) = parked().as_mut() {
        stream.recognizer = Some(recognizer);
        stream.open(engine, key);
    }
}

/// The stream of the recording that just stopped.
pub fn take() -> Option<LocalStream> {
    parked().take()
}

/// A cancel, or a dictation that goes elsewhere: the pieces are thrown away.
pub fn abort_parked() {
    let stream = parked().take();
    drop(stream);
}

#[cfg(test)]
mod tests;
