use crate::audio_feedback::{play_feedback_sound, play_feedback_sound_blocking, SoundType};
use crate::audio_toolkit::{is_microphone_access_denied, is_no_input_device_error, Capture};
use crate::cleanup::ProcessedText;
use crate::engine::EngineUsed;
use crate::managers::audio::AudioRecordingManager;
use crate::managers::history::HistoryManager;
use crate::managers::transcription::{ProcessingMode, Transcript, TranscriptionManager};
use crate::recently_cancelled::{self, Kept};
use crate::settings::{get_settings, OverlayStyle};
use crate::shortcut;
use crate::transcription_error::{FailureKind, TranscriptionError};
use crate::tray::{set_tray_state, TrayIconState};
use crate::user_alert::{self, Alert};
use crate::utils::{self, show_mic_lost_notice, show_recording_overlay, show_transcribing_overlay};
use crate::{ProcessingOperation, TranscriptionCoordinator};
use log::{debug, error};
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::Manager;
use tauri::{AppHandle, Emitter};

/// Shortcut binding ID for raw dictation (skips dictionary, text passes, and AI cleanup).
pub const RAW_BINDING_ID: &str = "transcribe_raw";

pub(crate) fn is_raw_binding(binding_id: &str) -> bool {
    binding_id == RAW_BINDING_ID
}

pub(crate) fn processing_mode_for(binding_id: &str) -> ProcessingMode {
    if is_raw_binding(binding_id) {
        ProcessingMode::Raw
    } else {
        ProcessingMode::Standard
    }
}

/// Decides whether `transcription` should be intercepted as a standalone voice
/// command instead of continuing to AI cleanup, paste, and History. Raw
/// dictations never intercept commands.
fn voice_command_for(
    settings: &crate::settings::AppSettings,
    mode: ProcessingMode,
    language: Option<&str>,
    transcription: &str,
) -> Option<crate::voice_commands::VoiceCommand> {
    if mode != ProcessingMode::Standard || !settings.voice_commands_enabled {
        return None;
    }
    crate::voice_commands::match_command(
        transcription,
        language.unwrap_or(&settings.selected_language),
    )
}

const CANCELLATION_POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Clone, serde::Serialize)]
struct RecordingErrorEvent {
    error_type: String,
    detail: Option<String>,
}

#[derive(Clone, serde::Serialize)]
struct TranscriptionErrorEvent {
    kind: FailureKind,
    detail: String,
}

/// Drop guard that finishes the cancellation lifecycle when the transcription
/// pipeline completes, even if the task unwinds.
struct FinishGuard {
    app: AppHandle,
    operation: ProcessingOperation,
    media_session: Option<u64>,
}
impl Drop for FinishGuard {
    fn drop(&mut self) {
        if let Some(session) = self.media_session {
            if let Some(audio) = self.app.try_state::<Arc<AudioRecordingManager>>() {
                audio.restore_media_for(session);
            }
        }
        if let Some(c) = self.app.try_state::<TranscriptionCoordinator>() {
            c.notify_processing_finished(self.operation.id());
        }
    }
}

/// Owns a newly-created recording until a history row commits it.
///
/// A pipeline cancellation, save failure, or panic drops this value and must
/// remove the unreferenced file. `commit` transfers ownership to history.
struct PendingWav {
    path: PathBuf,
    committed: bool,
}

impl PendingWav {
    /// Reserves a new path before asynchronous WAV writing begins.
    ///
    /// Exclusive creation makes the guard the sole owner of the path. If an
    /// existing history row refers to it, reservation fails and that file is
    /// left untouched.
    fn reserve(path: PathBuf) -> std::io::Result<Self> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(Self {
            path,
            committed: false,
        })
    }

    fn commit(&mut self) {
        self.committed = true;
    }

    /// Transfers deletion ownership to the blocking WAV writer. If the async
    /// pipeline is cancelled or dropped while that writer still runs, this
    /// guard remains alive in the worker and cannot remove the path underneath
    /// an active `WavWriter`.
    fn write(
        self,
        samples: Arc<Vec<f32>>,
    ) -> tauri::async_runtime::JoinHandle<(Self, anyhow::Result<()>)> {
        let path = self.path.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let result = crate::audio_toolkit::save_wav_file(&path, samples.as_slice());
            (self, result)
        })
    }
}

impl Drop for PendingWav {
    fn drop(&mut self) {
        if self.committed {
            return;
        }

        match fs::remove_file(&self.path) {
            Ok(()) => debug!("Removed uncommitted recording: {}", self.path.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => error!(
                "Failed to remove uncommitted recording {}: {}",
                self.path.display(),
                error
            ),
        }
    }
}

pub trait ShortcutAction: Send + Sync {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str);
    fn stop(
        &self,
        app: &AppHandle,
        binding_id: &str,
        shortcut_str: &str,
        operation: ProcessingOperation,
    );
}

struct TranscribeAction;

async fn complete_unless_cancelled<F, C>(operation: F, is_cancelled: C) -> Option<F::Output>
where
    F: Future,
    C: Fn() -> bool,
{
    tokio::pin!(operation);

    loop {
        if is_cancelled() {
            return None;
        }

        if let Ok(result) =
            tokio::time::timeout(CANCELLATION_POLL_INTERVAL, operation.as_mut()).await
        {
            return Some(result);
        }
    }
}

fn operation_was_cancelled(
    operation: &ProcessingOperation,
    recording_manager: &AudioRecordingManager,
    cancel_generation: u64,
) -> bool {
    operation.is_cancelled() || recording_manager.was_cancelled_since(cancel_generation)
}

/// History follows the irreversible paste boundary, not a later cancellation
/// request. `Skipped` retains the completed text for recovery when its output
/// failed, including a clipboard-only write failure.
fn paste_outcome_commits_history(outcome: crate::clipboard::PasteOutcome) -> bool {
    outcome != crate::clipboard::PasteOutcome::Cancelled
}

/// Waits for the WAV writer and checks the file it left. `Some` hands back
/// the guard of a verified recording; anything else drops the guard, which
/// removes the file, and answers `None`.
async fn settle_wav(
    writer: Option<tauri::async_runtime::JoinHandle<(PendingWav, anyhow::Result<()>)>>,
    path: &Path,
    expected_samples: usize,
) -> Option<PendingWav> {
    match writer?.await {
        Ok((wav, Ok(()))) => match crate::audio_toolkit::verify_wav_file(path, expected_samples) {
            Ok(()) => Some(wav),
            Err(e) => {
                error!("WAV verification failed: {}", e);
                None
            }
        },
        Ok((_, Err(e))) => {
            error!("Failed to save WAV file: {}", e);
            None
        }
        Err(e) => {
            error!("WAV save task panicked: {}", e);
            None
        }
    }
}

/// Commits a history row. `recording` names the verified WAV, if any. A
/// transcript whose recording could not be saved is still kept, with an empty
/// file name, so it never depends on the WAV write.
fn save_history(
    hm: &HistoryManager,
    recording: Option<&str>,
    pending_wav: &mut Option<PendingWav>,
    text: ProcessedText,
    source: EngineUsed,
) {
    match hm.save_entry(recording.unwrap_or_default().to_string(), text, source) {
        Ok(_) => {
            if recording.is_some() {
                if let Some(wav) = pending_wav.as_mut() {
                    wav.commit();
                }
            }
        }
        Err(error) => error!("Failed to save history entry: {error}"),
    }
}

impl ShortcutAction for TranscribeAction {
    fn start(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        let start_time = Instant::now();
        debug!("TranscribeAction::start called for binding: {}", binding_id);

        let rm = app.state::<Arc<AudioRecordingManager>>();
        if rm.is_stopping() {
            // The coordinator retries this press after the prior stop releases
            // the recorder; recording UI must wait for admission.
            debug!("Deferring recording start while a prior stop is active");
            return;
        }

        let kickoff_started = Instant::now();
        let rm_clone = Arc::clone(&rm);
        std::thread::spawn(move || {
            if let Err(e) = rm_clone.ensure_recorder() {
                debug!("Recorder pre-load failed: {}", e);
            }
        });
        let kickoff_elapsed = kickoff_started.elapsed();

        let binding_id = binding_id.to_string();
        let plan_started = Instant::now();
        let settings = get_settings(app);
        let is_always_on = settings.always_on_microphone;
        let plan_elapsed = plan_started.elapsed();

        let overlay_started = Instant::now();
        match settings.overlay_style {
            OverlayStyle::Minimal => show_recording_overlay(app),
            OverlayStyle::None => {}
        }
        let overlay_elapsed = overlay_started.elapsed();
        // After the overlay: both are built on the main thread, in this order,
        // and the user waits for the overlay.
        set_tray_state(app, TrayIconState::Recording);
        // Everything above runs before capture can begin, so each span here is
        // added keypress->capture latency.
        debug!(
            "start-path pre-recording steps: recorder_kickoff={:?} settings+stream_plan={:?} overlay={:?}",
            kickoff_elapsed, plan_elapsed, overlay_elapsed
        );
        debug!("Microphone mode - always_on: {}", is_always_on);

        let mut recording_error: Option<String> = None;
        let recording_start_time = Instant::now();
        let (tap, live) = crate::codex_stream::pair();
        let tap = crate::engine::local::stream::listen(tap);
        match rm.try_start_recording(&binding_id, Some(tap)) {
            Ok(readiness) => {
                debug!(
                    "Recording request accepted in {:?}; waiting for first microphone samples",
                    recording_start_time.elapsed()
                );
                recently_cancelled::wipe(app);
                crate::learn_words::stop_observing();
                let tm = Arc::clone(&app.state::<Arc<TranscriptionManager>>());
                let mode = processing_mode_for(&binding_id);
                crate::window_names::capture(context_reads(
                    &settings,
                    mode,
                    tm.local_can_boost(&settings),
                ));
                crate::codex_stream::park(live);
                // The stream first, so its handshake overlaps the speaking
                // time. Then the connection warm-up: it is quick, and the
                // local warm-up can block on a model load.
                std::thread::spawn(move || {
                    tm.open_cloud_stream();
                    tm.warm_cloud_connection();
                    tm.warm_if_local(mode);
                });
                let generation = readiness.generation();
                let app_clone = app.clone();
                let rm_clone = Arc::clone(&rm);
                std::thread::spawn(move || {
                    if !readiness.wait() {
                        debug!("Microphone readiness wait ended without receiving samples");
                        return;
                    }

                    // Development-only preview hook for evaluating the brief
                    // arming animation on hardware that normally starts too fast
                    // to make it visible.
                    #[cfg(debug_assertions)]
                    if let Ok(delay_ms) = std::env::var("MURMUR_DEBUG_MIC_READY_DELAY_MS")
                        .unwrap_or_default()
                        .parse::<u64>()
                    {
                        let delay_ms = delay_ms.min(10_000);
                        if delay_ms > 0 {
                            debug!("Delaying microphone-ready cue by {delay_ms}ms for UI preview");
                            std::thread::sleep(Duration::from_millis(delay_ms));
                        }
                    }

                    if !rm_clone.is_recording_readiness_current(generation) {
                        debug!("Microphone became ready for an inactive recording");
                        return;
                    }

                    debug!("Microphone is receiving samples; recording is ready");
                    utils::emit_recording_ready(&app_clone);

                    // The start chime is a readiness cue, so it must follow the
                    // first real input callback rather than Stream::play() or a
                    // fixed delay. The helper returns immediately when feedback
                    // is disabled; mute still follows the same readiness point.
                    if rm_clone.is_recording_readiness_current(generation) {
                        play_feedback_sound_blocking(&app_clone, SoundType::Start);
                    }
                    rm_clone.apply_media(generation);
                    rm_clone.apply_mute(generation);
                });
            }
            Err(e) => {
                debug!("Failed to start recording: {}", e);
                recording_error = Some(e);
            }
        }

        if recording_error.is_none() {
            // Dynamically register the cancel shortcut in a separate task to avoid deadlock
            shortcut::register_cancel_shortcut(app);
        } else {
            // Starting failed (for example due to blocked microphone permissions).
            // Revert UI state so we don't stay stuck in the recording overlay.
            utils::hide_recording_overlay(app);
            set_tray_state(app, TrayIconState::Idle);
            if let Some(err) = recording_error {
                let microphone_denied = is_microphone_access_denied(&err);
                let error_type = if microphone_denied {
                    "microphone_permission_denied"
                } else if is_no_input_device_error(&err) {
                    "no_input_device"
                } else {
                    "unknown"
                };
                user_alert::show(
                    app,
                    if microphone_denied {
                        Alert::MicrophoneDenied
                    } else {
                        Alert::RecordingFailed
                    },
                );
                let _ = app.emit(
                    "recording-error",
                    RecordingErrorEvent {
                        error_type: error_type.to_string(),
                        detail: Some(err),
                    },
                );
            }
        }

        debug!(
            "TranscribeAction::start completed in {:?}",
            start_time.elapsed()
        );
    }

    fn stop(
        &self,
        app: &AppHandle,
        binding_id: &str,
        _shortcut_str: &str,
        operation: ProcessingOperation,
    ) {
        // Prevent a slow microphone from emitting a ready event or start chime
        // after the user has already requested stop.
        app.state::<Arc<AudioRecordingManager>>()
            .invalidate_recording_readiness();

        let stop_time = Instant::now();
        debug!("TranscribeAction::stop called for binding: {}", binding_id);

        show_transcribing_overlay(app);
        set_tray_state(app, TrayIconState::Transcribing);

        // Unmute before playing audio feedback so the stop sound is audible
        let audio = app.state::<Arc<AudioRecordingManager>>();
        audio.remove_mute();
        let media_session = audio.current_recording_session();

        play_feedback_sound(app, SoundType::Stop);

        Self::run_pipeline(
            app,
            operation,
            Input::Recording {
                binding_id: binding_id.to_string(),
            },
            Some(media_session),
        );

        debug!(
            "TranscribeAction::stop completed in {:?}",
            stop_time.elapsed()
        );
    }
}

/// What a dictation transcribes.
enum Input {
    /// The recording `stop` ends now.
    Recording { binding_id: String },
    /// A cancelled dictation the user restored.
    Restored(Kept),
}

/// Restore: runs a cancelled dictation through the pipeline as if its
/// recording had just ended. It pastes into the app focused now, so cleanup
/// reads that window too.
pub(crate) fn restore(app: &AppHandle, operation: ProcessingOperation, kept: Kept) {
    let mode = if kept.raw {
        ProcessingMode::Raw
    } else {
        ProcessingMode::Standard
    };
    let settings = get_settings(app);
    let local_boosts = app
        .state::<Arc<TranscriptionManager>>()
        .local_can_boost(&settings);
    crate::window_names::capture(context_reads(&settings, mode, local_boosts));
    show_transcribing_overlay(app);
    set_tray_state(app, TrayIconState::Transcribing);
    shortcut::register_cancel_shortcut(app);
    TranscribeAction::run_pipeline(app, operation, Input::Restored(kept), None);
}

impl TranscribeAction {
    fn run_pipeline(
        app: &AppHandle,
        operation: ProcessingOperation,
        input: Input,
        media_session: Option<u64>,
    ) {
        let ah = app.clone();
        let rm = Arc::clone(&app.state::<Arc<AudioRecordingManager>>());
        let tm = Arc::clone(&app.state::<Arc<TranscriptionManager>>());
        let hm = Arc::clone(&app.state::<Arc<HistoryManager>>());
        let cancel_generation = rm.cancel_generation();
        // Its transcribing state showed just before: a newer dictation takes
        // the overlay after it, so a pill raised for this one by a late cancel
        // can tell them apart.
        let shown = utils::dictation_epoch();

        tauri::async_runtime::spawn(async move {
            let _guard = FinishGuard {
                app: ah.clone(),
                operation: operation.clone(),
                media_session,
            };
            debug!("Starting async transcription task");

            let stop_recording_time = Instant::now();
            let mode = match &input {
                Input::Recording { binding_id } => processing_mode_for(binding_id),
                Input::Restored(kept) => {
                    if kept.raw {
                        ProcessingMode::Raw
                    } else {
                        ProcessingMode::Standard
                    }
                }
            };
            let raw = mode == ProcessingMode::Raw;
            let mut live = crate::managers::transcription::Listeners::default();
            let captured = match input {
                Input::Recording { binding_id } => {
                    let reopening = Arc::clone(&tm);
                    tauri::async_runtime::spawn_blocking(move || {
                        reopening.reopen_cloud_connection()
                    });
                    // Waits for the release tail.
                    let capture = crate::runtime::blocking(|| {
                        rm.stop_recording(&binding_id, cancel_generation)
                    });
                    // Taken after the stop: a cancel during the release tail
                    // still finds the stream parked and closes it.
                    live.cloud = crate::codex_stream::take();
                    live.local = crate::engine::local::stream::take();
                    capture.map(|capture| (capture, None))
                }
                Input::Restored(mut kept) => {
                    let samples = std::mem::take(&mut kept.samples);
                    let transcript = kept.transcript.take();
                    Some((
                        Capture {
                            samples,
                            mic_lost: false,
                        },
                        transcript,
                    ))
                }
            };
            if let Some((Capture { samples, mic_lost }, kept_transcript)) = captured {
                debug!(
                    "Recording stopped and samples retrieved in {:?}, sample count: {}",
                    stop_recording_time.elapsed(),
                    samples.len()
                );

                if operation_was_cancelled(&operation, &rm, cancel_generation) {
                    debug!("Transcription operation cancelled after recording stop");
                    recently_cancelled::keep(&ah, samples, kept_transcript, raw, shown);
                    return;
                }

                if samples.is_empty() {
                    debug!("Recording produced no audio samples; skipping persistence");
                    if mic_lost {
                        show_mic_lost_notice(&ah, &operation);
                    }
                } else {
                    // After the stop, which must not wait for a window still
                    // being read, and never for a cancelled dictation: the
                    // next one may be reading its own window by now.
                    let window = crate::window_names::collect();
                    let language =
                        language_for(&get_settings(&ah), window.kind).map(str::to_string);
                    let (samples, captured) = pad_short_capture(samples);
                    // Save WAV concurrently with transcription
                    let sample_count = samples.len();
                    let samples = Arc::new(samples);
                    let file_name = format!(
                        "murmur-{}.wav",
                        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
                    );
                    let wav_path = hm.recordings_dir().join(&file_name);
                    let pending_wav = match PendingWav::reserve(wav_path.clone()) {
                        Ok(wav) => Some(wav),
                        Err(error) => {
                            error!(
                                "Failed to reserve WAV path {}: {}",
                                wav_path.display(),
                                error
                            );
                            None
                        }
                    };
                    let wav_handle = pending_wav.map(|wav| wav.write(Arc::clone(&samples)));

                    if crate::codex_transcribe::upload_size_for_samples(sample_count)
                        > crate::codex_transcribe::UPLOAD_SOFT_LIMIT_BYTES
                    {
                        user_alert::show(&ah, Alert::LongRecording);
                    }
                    let transcription_time = Instant::now();
                    // A dictation cancelled after the engine answered is
                    // restored from its transcript.
                    let transcription_result = match kept_transcript {
                        Some(transcript) => Ok(transcript),
                        None => {
                            tm.transcribe_samples_in(
                                Arc::clone(&samples),
                                operation.clone(),
                                language.as_deref(),
                                &window.boost_terms,
                                live,
                                mode,
                            )
                            .await
                        }
                    };

                    if operation_was_cancelled(&operation, &rm, cancel_generation) {
                        debug!("Transcription operation cancelled before output handling");
                        keep_cancelled(
                            &ah,
                            samples,
                            captured,
                            transcription_result.ok(),
                            raw,
                            shown,
                        );
                        return;
                    }

                    match transcription_result {
                        Ok(crate::managers::transcription::Transcript {
                            text: transcription,
                            dictionary_fixes,
                            source,
                            pass_language,
                        }) => {
                            debug!(
                                "Transcription completed in {:?} ({} characters)",
                                transcription_time.elapsed(),
                                transcription.chars().count()
                            );

                            if let Some(command) = voice_command_for(
                                &get_settings(&ah),
                                mode,
                                language.as_deref(),
                                &transcription,
                            ) {
                                match crate::voice_commands::execute(
                                    command,
                                    ah.clone(),
                                    operation.clone(),
                                )
                                .await
                                {
                                    crate::voice_commands::CommandOutcome::Executed => {
                                        log::info!("Executed voice command: {command:?}");
                                        if mic_lost {
                                            show_mic_lost_notice(&ah, &operation);
                                        }
                                    }
                                    crate::voice_commands::CommandOutcome::Cancelled => {
                                        debug!("Voice command cancelled before execution");
                                    }
                                    crate::voice_commands::CommandOutcome::NoTarget => {
                                        debug!(
                                            "Skipped voice command {command:?}: no frontmost target"
                                        );
                                        if mic_lost {
                                            show_mic_lost_notice(&ah, &operation);
                                        }
                                    }
                                    crate::voice_commands::CommandOutcome::Failed(error) => {
                                        log::warn!(
                                            "Failed to execute voice command {command:?}: {error}"
                                        );
                                        if mic_lost {
                                            show_mic_lost_notice(&ah, &operation);
                                        }
                                    }
                                }
                                return;
                            }

                            let processed = match mode {
                                ProcessingMode::Raw => raw_output(transcription.clone()),
                                ProcessingMode::Standard => {
                                    let Some(processed) = complete_unless_cancelled(
                                        process_transcription_output_in(
                                            &ah,
                                            &transcription,
                                            pass_language,
                                            window,
                                            &operation,
                                            language.as_deref(),
                                        ),
                                        || {
                                            operation_was_cancelled(
                                                &operation,
                                                &rm,
                                                cancel_generation,
                                            )
                                        },
                                    )
                                    .await
                                    else {
                                        debug!("Transcription operation cancelled during output handling");
                                        keep_cancelled(
                                            &ah,
                                            samples,
                                            captured,
                                            Some(Transcript {
                                                text: transcription,
                                                dictionary_fixes,
                                                source,
                                                pass_language,
                                            }),
                                            raw,
                                            shown,
                                        );
                                        return;
                                    };
                                    processed
                                }
                            };
                            let final_text = processed.text.clone();

                            if final_text.is_empty() {
                                if operation_was_cancelled(&operation, &rm, cancel_generation) {
                                    debug!("Transcription operation cancelled before history save");
                                    keep_cancelled(
                                        &ah,
                                        samples,
                                        captured,
                                        Some(Transcript {
                                            text: transcription,
                                            dictionary_fixes,
                                            source,
                                            pass_language,
                                        }),
                                        raw,
                                        shown,
                                    );
                                    return;
                                }

                                let mut pending_wav =
                                    settle_wav(wav_handle, &wav_path, sample_count).await;
                                if pending_wav.is_some() {
                                    save_history(
                                        &hm,
                                        Some(file_name.as_str()),
                                        &mut pending_wav,
                                        processed,
                                        source,
                                    );
                                }
                                // A cancel during the save leaves the
                                // overlay to the dictation after it.
                                if mic_lost {
                                    show_mic_lost_notice(&ah, &operation);
                                }
                            } else {
                                // `clipboard::paste` owns its native
                                // main-thread transactions and waits through
                                // the cancellable delayed auto-submit. Once
                                // injection has crossed its atomic boundary,
                                // a late cancellation can only suppress
                                // auto-submit; it must not discard history for
                                // text the user already received.
                                let delivered = match crate::clipboard::paste(
                                    final_text.clone(),
                                    ah.clone(),
                                    operation.clone(),
                                    mic_lost,
                                )
                                .await
                                {
                                    Ok(outcome) if !paste_outcome_commits_history(outcome) => {
                                        debug!("Transcription operation cancelled before paste execution");
                                        keep_cancelled(
                                            &ah,
                                            samples,
                                            captured,
                                            Some(Transcript {
                                                text: transcription,
                                                dictionary_fixes,
                                                source,
                                                pass_language,
                                            }),
                                            raw,
                                            shown,
                                        );
                                        return;
                                    }
                                    Ok(outcome) => {
                                        if outcome == crate::clipboard::PasteOutcome::Injected {
                                            crate::learn_words::watch_pasted_text(
                                                &ah,
                                                final_text.clone(),
                                            );
                                        }
                                        // The warning follows the copy pill
                                        // (`Notice::Copy { mic_lost_next }`),
                                        // and a failed paste shows its error.
                                        if mic_lost
                                            && matches!(
                                                outcome,
                                                crate::clipboard::PasteOutcome::Injected
                                                    | crate::clipboard::PasteOutcome::IntentionalNone
                                            )
                                        {
                                            show_mic_lost_notice(&ah, &operation);
                                        }
                                        outcome != crate::clipboard::PasteOutcome::Skipped
                                    }
                                    Err(error) => {
                                        error!("Failed to paste transcription: {error}");
                                        false
                                    }
                                };
                                // Resume paused media or restore lowered volume
                                // right after the paste finishes, without
                                // waiting for WAV settlement or history save.
                                if let Some(session) = media_session {
                                    rm.restore_media_for(session);
                                }
                                // Only a delivered dictation counts: the
                                // frontmost app is then the one that got it.
                                if delivered {
                                    crate::insights::record_dictation(
                                        &ah,
                                        &final_text,
                                        sample_count,
                                        dictionary_fixes,
                                    );
                                }
                                // The recording is settled only now, after the
                                // paste: the text never waits for the WAV
                                // writer or its check. The transcript is kept
                                // whatever happened to the paste or the WAV:
                                // history first, then the clipboard as the
                                // immediate way back.
                                let mut pending_wav =
                                    settle_wav(wav_handle, &wav_path, sample_count).await;
                                let recording = pending_wav.is_some().then_some(file_name.as_str());
                                save_history(&hm, recording, &mut pending_wav, processed, source);
                                if !delivered {
                                    error!("Transcription output could not be delivered");
                                    crate::clipboard::copy_for_recovery(&ah, final_text);
                                    let _ = ah.emit("paste-error", ());
                                    user_alert::show(&ah, Alert::PasteFailed);
                                }
                            }
                        }
                        Err(err) => {
                            if operation_was_cancelled(&operation, &rm, cancel_generation) {
                                debug!(
                                    "Transcription operation cancelled after transcription error"
                                );
                                keep_cancelled(&ah, samples, captured, None, raw, shown);
                                return;
                            }

                            error!("Transcription failed: {:#}", err);
                            let kind = TranscriptionError::kind_of(&err);
                            let _ = ah.emit(
                                "transcription-error",
                                TranscriptionErrorEvent {
                                    kind,
                                    detail: format!("{err:#}"),
                                },
                            );
                            user_alert::show(&ah, Alert::Transcription(kind));
                            // Save entry with empty text so user can retry
                            let mut pending_wav =
                                settle_wav(wav_handle, &wav_path, sample_count).await;
                            if pending_wav.is_some() {
                                if operation_was_cancelled(&operation, &rm, cancel_generation) {
                                    debug!("Transcription operation cancelled before failed history save");
                                    keep_cancelled(&ah, samples, captured, None, raw, shown);
                                    return;
                                }
                                // Nothing transcribed it; Retry records the
                                // engine that does.
                                save_history(
                                    &hm,
                                    Some(file_name.as_str()),
                                    &mut pending_wav,
                                    ProcessedText::unprocessed(String::new()),
                                    EngineUsed {
                                        engine: get_settings(&ah).transcription_engine,
                                        fallback: None,
                                    },
                                );
                            }
                        }
                    }
                }
            } else {
                debug!("No samples retrieved from recording stop");
            }
        });
    }
}

struct CancelAction;

impl ShortcutAction for CancelAction {
    fn start(&self, app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        if let Some(coordinator) = app.try_state::<TranscriptionCoordinator>() {
            coordinator.send_cancel_shortcut();
        } else {
            utils::cancel_current_operation_before_coordinator(app);
        }
    }

    fn stop(
        &self,
        _app: &AppHandle,
        _binding_id: &str,
        _shortcut_str: &str,
        _operation: ProcessingOperation,
    ) {
    }
}

pub static ACTION_MAP: Lazy<HashMap<String, Arc<dyn ShortcutAction>>> = Lazy::new(|| {
    let mut map = HashMap::new();
    map.insert(
        "transcribe".to_string(),
        Arc::new(TranscribeAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        RAW_BINDING_ID.to_string(),
        Arc::new(TranscribeAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "cancel".to_string(),
        Arc::new(CancelAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        crate::paste_history::BINDING_ID.to_string(),
        Arc::new(crate::paste_history::PasteHistoryAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        crate::paste_last::BINDING_ID.to_string(),
        Arc::new(crate::paste_last::PasteLastAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        crate::meetings::BINDING_ID.to_string(),
        Arc::new(crate::meetings::MeetingToggleAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        crate::meetings::live::PASTE_BINDING_ID.to_string(),
        Arc::new(crate::meetings::live::paste::PasteNewAction) as Arc<dyn ShortcutAction>,
    );
    map
});

mod cancelled;
mod kind_style;
mod output;
#[cfg(test)]
use cancelled::captured_audio;
use cancelled::{keep_cancelled, pad_short_capture};
pub(crate) use kind_style::language_for;
use kind_style::style_for;
pub(crate) use output::process_transcription_output_in;
#[cfg(test)]
use output::{cleanup_plan, deliver, CleanupPlan, PROMPT_MIN_WORDS, SHORT_DICTATION_WORDS};
use output::{context_reads, raw_output};

#[cfg(test)]
mod tests;
