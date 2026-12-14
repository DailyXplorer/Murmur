use crate::actions::ACTION_MAP;
use crate::dictation_gesture::{Gesture, Intent, Key};
use crate::managers::audio::AudioRecordingManager;
use crate::{OperationId, ProcessingOperation};
use log::{debug, error, warn};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const DEBOUNCE: Duration = Duration::from_millis(30);
const START_RETRY_DELAY: Duration = Duration::from_millis(25);
pub(crate) const QUIT_DRAIN_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_RECORDING_DURATION: Duration =
    Duration::from_secs(crate::audio_toolkit::constants::MAX_RECORDING_SECONDS);
/// How long before the recording cap the user is told it will stop.
pub(crate) const LIMIT_WARNING_LEAD: Duration = Duration::from_secs(60);
/// Dictations at or above this duration ask for a second cancel shortcut
/// press before cancelling, so an accidental Escape does not lose them.
pub(crate) const LONG_CANCEL_THRESHOLD: Duration = Duration::from_secs(10);
/// How long the second cancel shortcut press has to confirm after the first.
pub(crate) const CANCEL_CONFIRM_WINDOW: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CancelConfirm {
    armed_at: Instant,
    expires_at: Instant,
}

/// A press that arrived while the prior recording still owns the recorder.
/// Keep the user input and retry it after the trailing stop completes instead
/// of recording a phantom start or requiring another keypress.
struct PendingStart {
    binding_id: String,
    hotkey_string: String,
    deadline: Instant,
}

struct ActiveRecording {
    binding_id: String,
    hotkey_string: String,
    started_at: Instant,
    deadline: Instant,
    limit_warned: bool,
    cancel_confirm: Option<CancelConfirm>,
}

/// Commands processed sequentially by the coordinator thread.
enum Command {
    /// A press or release of the recording shortcut, stamped when it fired so
    /// a busy queue cannot stretch a tap into a hold.
    Key {
        binding_id: String,
        hotkey_string: String,
        key: Key,
        at: Instant,
    },
    /// A remote toggle from the CLI or SIGUSR2.
    Toggle {
        binding_id: String,
        hotkey_string: String,
    },
    /// Local cancellation from the tray or the webview.
    ///
    /// This must be processed here rather than at the source, because the
    /// coordinator's stage is authoritative while `stop_recording` runs on an
    /// async worker and the audio manager can still report recording active.
    Cancel,
    /// Cancellation from the cancel keyboard shortcut (Escape by default).
    /// Long dictations ask once on the overlay before cancelling.
    CancelShortcut {
        at: Instant,
    },
    RemoteCancel,
    /// Paste the latest transcription again. Admitted only while idle, so it
    /// never interleaves with a dictation's own paste.
    PasteLast,
    PasteHistory,
    PasteMeeting,
    /// Run the last cancelled dictation through the pipeline. Admitted only
    /// while idle, like `PasteLast`.
    RestoreCancelled,
    Shutdown,
    ProcessingFinished(OperationId),
}

/// Coordinates the short interval in which an irreversible Cmd+V has been
/// posted but its modifier-release receipt is still outstanding. It is
/// separate from provider state so quit can keep AppKit alive without waiting
/// on a network request or a provider mutex.
struct ShutdownDrain {
    closing: std::sync::atomic::AtomicBool,
    exit_allowed: std::sync::atomic::AtomicBool,
    finished: Mutex<bool>,
    finished_cv: Condvar,
}

impl ShutdownDrain {
    fn new() -> Self {
        Self {
            closing: std::sync::atomic::AtomicBool::new(false),
            exit_allowed: std::sync::atomic::AtomicBool::new(false),
            finished: Mutex::new(false),
            finished_cv: Condvar::new(),
        }
    }

    fn begin(&self) -> bool {
        !self.closing.swap(true, std::sync::atomic::Ordering::AcqRel)
    }

    fn is_closing(&self) -> bool {
        self.closing.load(std::sync::atomic::Ordering::Acquire)
    }

    fn allow_exit(&self) -> bool {
        self.exit_allowed.load(std::sync::atomic::Ordering::Acquire)
    }

    fn finish(&self) {
        *self
            .finished
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
        self.finished_cv.notify_all();
    }

    fn wait_bounded(&self, timeout: Duration) -> bool {
        let finished = self
            .finished
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (finished, _) = self
            .finished_cv
            .wait_timeout_while(finished, timeout, |finished| !*finished)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *finished
    }

    fn permit_exit(&self) {
        self.exit_allowed
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Pipeline lifecycle, owned exclusively by the coordinator thread.
enum Stage {
    Idle,
    Recording(ActiveRecording),
    Processing {
        operation: ProcessingOperation,
        confirm_cancel: bool,
        cancel_confirm: Option<CancelConfirm>,
    },
}

fn limit_warning_at(recording: &ActiveRecording) -> Instant {
    recording
        .deadline
        .checked_sub(LIMIT_WARNING_LEAD)
        .unwrap_or(recording.deadline)
}

fn cancel_confirm_deadline(stage: &Stage) -> Option<Instant> {
    match stage {
        Stage::Recording(recording) => recording.cancel_confirm.map(|confirm| confirm.expires_at),
        Stage::Processing { cancel_confirm, .. } => {
            cancel_confirm.map(|confirm| confirm.expires_at)
        }
        Stage::Idle => None,
    }
}

fn next_deadline(
    stage: &Stage,
    gesture: Gesture,
    pending_start: Option<&PendingStart>,
) -> Option<Instant> {
    let recording_deadline = match stage {
        Stage::Recording(recording) if recording.limit_warned => Some(recording.deadline),
        Stage::Recording(recording) => Some(limit_warning_at(recording)),
        _ => None,
    };
    [
        gesture.deadline(),
        pending_start.map(|pending| pending.deadline),
        recording_deadline,
        cancel_confirm_deadline(stage),
    ]
    .into_iter()
    .flatten()
    .min()
}

/// Clears a pending cancel confirmation once its window has elapsed.
fn take_due_cancel_confirm_expiry(stage: &mut Stage, now: Instant) -> bool {
    let slot = match stage {
        Stage::Recording(recording) => &mut recording.cancel_confirm,
        Stage::Processing { cancel_confirm, .. } => cancel_confirm,
        Stage::Idle => return false,
    };
    if slot.is_some_and(|confirm| confirm.expires_at <= now) {
        *slot = None;
        true
    } else {
        false
    }
}

fn is_long_recording(started_at: Instant, at: Instant) -> bool {
    at.saturating_duration_since(started_at) >= LONG_CANCEL_THRESHOLD
}

/// What a press of the cancel shortcut does for the current stage.
#[derive(Debug, PartialEq, Eq)]
enum CancelShortcutDecision {
    /// Cancel right away (short dictation, idle, overlay disabled, or second
    /// press inside the confirmation window).
    CancelNow,
    /// First press on a long dictation: arm the window and show the prompt.
    AskConfirm,
    /// Mechanical bounce right after the first press: keep waiting.
    IgnoreBounce,
}

fn decide_cancel_shortcut(
    stage: &mut Stage,
    at: Instant,
    overlay_enabled: bool,
) -> CancelShortcutDecision {
    if !overlay_enabled {
        return CancelShortcutDecision::CancelNow;
    }
    let (needs_confirm, slot) = match stage {
        Stage::Idle => return CancelShortcutDecision::CancelNow,
        Stage::Recording(recording) => (
            is_long_recording(recording.started_at, at),
            &mut recording.cancel_confirm,
        ),
        Stage::Processing {
            confirm_cancel,
            cancel_confirm,
            ..
        } => (*confirm_cancel, cancel_confirm),
    };
    if let Some(confirm) = *slot {
        if at < confirm.expires_at {
            if is_bounce(Some(confirm.armed_at), at) {
                return CancelShortcutDecision::IgnoreBounce;
            }
            *slot = None;
            return CancelShortcutDecision::CancelNow;
        }
        *slot = None;
    }
    if needs_confirm {
        *slot = Some(CancelConfirm {
            armed_at: at,
            expires_at: at + CANCEL_CONFIRM_WINDOW,
        });
        CancelShortcutDecision::AskConfirm
    } else {
        CancelShortcutDecision::CancelNow
    }
}

fn take_due_start(
    stage: &Stage,
    pending_start: &mut Option<PendingStart>,
    now: Instant,
) -> Option<(String, String)> {
    if !matches!(stage, Stage::Idle) {
        *pending_start = None;
        return None;
    }
    pending_start
        .as_ref()
        .is_some_and(|pending| pending.deadline <= now)
        .then(|| pending_start.take())
        .flatten()
        .map(|pending| (pending.binding_id, pending.hotkey_string))
}

fn take_due_limit_stop(stage: &Stage, now: Instant) -> Option<(String, String)> {
    match stage {
        Stage::Recording(recording) if recording.deadline <= now => Some((
            recording.binding_id.clone(),
            recording.hotkey_string.clone(),
        )),
        _ => None,
    }
}

/// Returns true once per recording, when the cap is `LIMIT_WARNING_LEAD` away.
fn take_due_limit_warning(stage: &mut Stage, now: Instant) -> bool {
    match stage {
        Stage::Recording(recording)
            if !recording.limit_warned && limit_warning_at(recording) <= now =>
        {
            recording.limit_warned = true;
            true
        }
        _ => false,
    }
}

/// What the coordinator handles next, once the recording cap is checked.
enum Next {
    Command(Command),
    /// The double-tap window closed with no second press queued.
    GestureExpired(Gesture),
    /// Nothing is queued and no gesture deadline has passed.
    Wait,
    Closed,
}

/// Reads a queued command before it judges the gesture deadline. Key events
/// carry the time they fired, so a second tap that queued while the coordinator
/// was busy (for example opening a slow microphone) still lands inside the
/// window. Only an empty queue proves that no second press came in time.
fn next_step(rx: &Receiver<Command>, gesture: Gesture, now: Instant) -> Next {
    match rx.try_recv() {
        Ok(cmd) => Next::Command(cmd),
        Err(mpsc::TryRecvError::Disconnected) => Next::Closed,
        Err(mpsc::TryRecvError::Empty) => match gesture.on_deadline(now) {
            (expired, Intent::Discard) => Next::GestureExpired(expired),
            _ => Next::Wait,
        },
    }
}

fn is_bounce(last_press: Option<Instant>, at: Instant) -> bool {
    last_press.is_some_and(|previous| at.saturating_duration_since(previous) < DEBOUNCE)
}

/// The binding that owns the active recording or queued start, if any.
fn active_binding_id<'a>(
    stage: &'a Stage,
    pending_start: Option<&'a PendingStart>,
) -> Option<&'a str> {
    match stage {
        Stage::Recording(recording) => Some(recording.binding_id.as_str()),
        _ => pending_start.map(|pending| pending.binding_id.as_str()),
    }
}

/// Whether `binding_id` may drive the gesture machine right now. While another
/// dictation shortcut owns the recording (or queued start), key events from
/// the second dictation shortcut are ignored so they cannot corrupt the active
/// gesture.
fn accepts_key(stage: &Stage, pending_start: Option<&PendingStart>, binding_id: &str) -> bool {
    active_binding_id(stage, pending_start).is_none_or(|active| active == binding_id)
}

/// A gesture only means something while its recording exists or is queued.
/// Otherwise (busy pipeline, microphone failure, finished recording) the next
/// press must start afresh rather than stop a recording that is not there.
fn gesture_has_recording(stage: &Stage, pending_start: Option<&PendingStart>) -> bool {
    active_binding_id(stage, pending_start).is_some()
}

fn finish_cancel(stage: &mut Stage, pending_start: &mut Option<PendingStart>) {
    *pending_start = None;
    *stage = Stage::Idle;
}

/// Returns whether cancellation may move the stage to Idle immediately.
/// After a paste claim, wait for the modifier-release receipt.
fn request_cancel(stage: &Stage) -> bool {
    match stage {
        Stage::Processing { operation, .. } => operation.cancel(),
        Stage::Idle | Stage::Recording(_) => true,
    }
}

fn begin_history_pick(stage: &mut Stage, operation: ProcessingOperation) -> bool {
    if !matches!(stage, Stage::Idle) {
        return false;
    }
    // Reserve the operation while choosing too. A recording may neither
    // replace its destination nor race the paste on Return.
    *stage = Stage::Processing {
        operation,
        confirm_cancel: false,
        cancel_confirm: None,
    };
    true
}

/// Restore starts a pipeline of its own, so it waits for the stage that no
/// dictation records, transcribes or pastes in.
fn admits_restore(stage: &Stage) -> bool {
    matches!(stage, Stage::Idle)
}

fn is_current_processing(stage: &Stage, id: OperationId) -> bool {
    matches!(stage, Stage::Processing { operation, .. } if operation.id() == id)
}

fn queue_local_cancel(tx: &Sender<Command>) -> Result<(), mpsc::SendError<Command>> {
    tx.send(Command::Cancel)
}

fn queue_cancel_shortcut(
    tx: &Sender<Command>,
    at: Instant,
) -> Result<(), mpsc::SendError<Command>> {
    tx.send(Command::CancelShortcut { at })
}

/// State owned by the coordinator thread.
struct Worker {
    app: AppHandle,
    shutdown_drain: Arc<ShutdownDrain>,
    stage: Stage,
    gesture: Gesture,
    pending_start: Option<PendingStart>,
    next_operation_id: u64,
    last_press: Option<Instant>,
}

impl Worker {
    fn run(mut self, rx: Receiver<Command>) {
        loop {
            // Check deadlines before receiving so a continuously busy
            // channel cannot postpone the hard recording limit.
            let now = Instant::now();
            if let Some((binding_id, hotkey_string)) = take_due_limit_stop(&self.stage, now) {
                warn!("Recording reached the 15-minute duration limit; stopping safely");
                self.gesture = Gesture::Idle;
                self.stop(&binding_id, &hotkey_string);
                continue;
            }

            if take_due_limit_warning(&mut self.stage, now) {
                crate::user_alert::show(&self.app, crate::user_alert::Alert::RecordingLimitSoon);
                continue;
            }

            let cmd = match next_step(&rx, self.gesture, now) {
                Next::Command(cmd) => cmd,
                Next::GestureExpired(gesture) => {
                    self.gesture = gesture;
                    self.discard();
                    continue;
                }
                Next::Closed => break,
                Next::Wait => {
                    if take_due_cancel_confirm_expiry(&mut self.stage, now) {
                        crate::overlay::clear_cancel_confirm_overlay(&self.app);
                        continue;
                    }

                    if let Some((binding_id, hotkey_string)) =
                        take_due_start(&self.stage, &mut self.pending_start, now)
                    {
                        self.pending_start =
                            start(&self.app, &mut self.stage, &binding_id, &hotkey_string);
                        self.forget_gesture_without_recording();
                        continue;
                    }

                    // Wake at the next deadline and come back through the
                    // queue check above rather than judging it here.
                    match next_deadline(&self.stage, self.gesture, self.pending_start.as_ref()) {
                        Some(deadline) => match rx
                            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        {
                            Ok(cmd) => cmd,
                            Err(mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        },
                        None => match rx.recv() {
                            Ok(cmd) => cmd,
                            Err(_) => break,
                        },
                    }
                }
            };
            self.handle(cmd);
        }
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Key {
                binding_id,
                hotkey_string,
                key,
                at,
            } => {
                if !accepts_key(&self.stage, self.pending_start.as_ref(), &binding_id) {
                    debug!("Ignoring key event for '{binding_id}': another dictation shortcut is active");
                    return;
                }
                if key == Key::Press {
                    if is_bounce(self.last_press, at) {
                        debug!("Debounced press for '{binding_id}'");
                        return;
                    }
                    self.last_press = Some(at);
                }
                let (gesture, intent) = self.gesture.on_key(key, at);
                self.gesture = gesture;
                self.apply(intent, &binding_id, &hotkey_string);
            }
            Command::Toggle {
                binding_id,
                hotkey_string,
            } => {
                let (gesture, intent) = self.gesture.on_toggle();
                self.gesture = gesture;
                let target_binding = match (&self.stage, intent) {
                    (Stage::Recording(recording), Intent::Stop) => recording.binding_id.clone(),
                    _ => binding_id,
                };
                self.apply(intent, &target_binding, &hotkey_string);
            }
            Command::Cancel | Command::RemoteCancel => {
                self.cancel_now();
            }
            Command::CancelShortcut { at } => {
                let overlay_enabled = crate::settings::get_settings(&self.app).overlay_style
                    != crate::settings::OverlayStyle::None;
                match decide_cancel_shortcut(&mut self.stage, at, overlay_enabled) {
                    CancelShortcutDecision::CancelNow => self.cancel_now(),
                    CancelShortcutDecision::AskConfirm => {
                        debug!("Asking for a second cancel press on a long dictation");
                        crate::overlay::show_cancel_confirm_overlay(&self.app);
                    }
                    CancelShortcutDecision::IgnoreBounce => {
                        debug!("Debounced cancel shortcut press");
                    }
                }
            }
            Command::PasteHistory => {
                let operation = self.next_operation();
                if begin_history_pick(&mut self.stage, operation.clone()) {
                    crate::paste_history::spawn(&self.app, operation);
                }
            }
            Command::PasteLast => {
                if matches!(self.stage, Stage::Idle) {
                    let operation = self.next_operation();
                    self.stage = Stage::Processing {
                        operation: operation.clone(),
                        confirm_cancel: false,
                        cancel_confirm: None,
                    };
                    crate::paste_last::spawn(&self.app, operation);
                } else {
                    debug!("Ignoring paste-last request: dictation in progress");
                }
            }
            Command::PasteMeeting => {
                if matches!(self.stage, Stage::Idle) {
                    let operation = self.next_operation();
                    self.stage = Stage::Processing {
                        operation: operation.clone(),
                        confirm_cancel: false,
                        cancel_confirm: None,
                    };
                    crate::meetings::live::paste::spawn(&self.app, operation);
                } else {
                    debug!("Ignoring meeting paste request: dictation in progress");
                }
            }
            Command::RestoreCancelled => {
                if !admits_restore(&self.stage) {
                    debug!("Ignoring restore request: dictation in progress");
                    return;
                }
                let kept = self
                    .app
                    .try_state::<Arc<crate::recently_cancelled::RecentlyCancelled>>()
                    .and_then(|slot| slot.take());
                let Some(kept) = kept else {
                    debug!("Ignoring restore request: nothing kept");
                    return;
                };
                let confirm_cancel = kept.duration() >= LONG_CANCEL_THRESHOLD;
                let operation = self.next_operation();
                self.stage = Stage::Processing {
                    operation: operation.clone(),
                    confirm_cancel,
                    cancel_confirm: None,
                };
                crate::actions::restore(&self.app, operation, kept);
            }
            Command::Shutdown => {
                self.gesture = Gesture::Idle;
                let may_return_idle = request_cancel(&self.stage);
                crate::utils::cancel_current_operation_from_coordinator(&self.app);
                if may_return_idle {
                    finish_cancel(&mut self.stage, &mut self.pending_start);
                    self.shutdown_drain.finish();
                } else {
                    self.pending_start = None;
                }
            }
            Command::ProcessingFinished(id) => {
                if is_current_processing(&self.stage, id) {
                    self.stage = Stage::Idle;
                    crate::shortcut::unregister_cancel_shortcut(&self.app);
                    crate::tray::change_tray_icon(&self.app, crate::tray::TrayIconState::Idle);
                    crate::utils::hide_recording_overlay(&self.app);
                    if self.shutdown_drain.is_closing() {
                        self.shutdown_drain.finish();
                    }
                } else {
                    debug!(
                        "Ignoring stale transcription completion for operation {}",
                        id.0
                    );
                }
            }
        }
    }

    fn apply(&mut self, intent: Intent, binding_id: &str, hotkey_string: &str) {
        match intent {
            Intent::None | Intent::LockHandsFree => {}
            Intent::Start | Intent::StartHandsFree => {
                if matches!(self.stage, Stage::Idle) {
                    self.pending_start =
                        start(&self.app, &mut self.stage, binding_id, hotkey_string);
                } else {
                    debug!("Ignoring press for '{binding_id}': pipeline busy");
                }
            }
            Intent::Stop => match &self.stage {
                Stage::Recording(recording) if recording.binding_id == binding_id => {
                    self.stop(binding_id, hotkey_string);
                }
                _ => self.pending_start = None,
            },
            Intent::Discard => self.discard(),
            Intent::Restart => {
                self.discard();
                self.apply(Intent::Start, binding_id, hotkey_string);
            }
        }
        self.forget_gesture_without_recording();
    }

    /// Drops a lone short tap's recording without uploading it.
    fn discard(&mut self) {
        self.pending_start = None;
        if matches!(self.stage, Stage::Recording(_)) {
            debug!("Discarding a single short tap");
            crate::utils::cancel_current_operation_from_coordinator(&self.app);
            self.stage = Stage::Idle;
        }
    }

    fn forget_gesture_without_recording(&mut self) {
        if !gesture_has_recording(&self.stage, self.pending_start.as_ref()) {
            self.gesture = Gesture::Idle;
        }
    }

    fn next_operation(&mut self) -> ProcessingOperation {
        let operation = ProcessingOperation::new(OperationId(self.next_operation_id));
        self.next_operation_id = self.next_operation_id.wrapping_add(1);
        operation
    }

    fn cancel_now(&mut self) {
        self.gesture = Gesture::Idle;
        // Remote single-instance actions share this queue with
        // remote toggles, and local cancellations must make the
        // same decision from this authoritative stage. In
        // particular, `stop_recording` moves us to Processing
        // before its worker releases the audio manager, so that
        // manager can still report recording active here.
        let may_return_idle = request_cancel(&self.stage);
        crate::utils::cancel_and_keep_from_coordinator(&self.app);
        if may_return_idle {
            finish_cancel(&mut self.stage, &mut self.pending_start);
        } else {
            // A Cmd+V was already posted. The async paste future
            // will suppress delayed Enter and FinishGuard will
            // transition to Idle after the modifier-release
            // receipt.
            self.pending_start = None;
        }
    }

    fn stop(&mut self, binding_id: &str, hotkey_string: &str) {
        let Some(action) = ACTION_MAP.get(binding_id) else {
            warn!("No action in ACTION_MAP for '{binding_id}'");
            return;
        };
        let confirm_cancel = match &self.stage {
            Stage::Recording(recording) => is_long_recording(recording.started_at, Instant::now()),
            _ => false,
        };
        let operation = self.next_operation();
        self.stage = Stage::Processing {
            operation: operation.clone(),
            confirm_cancel,
            cancel_confirm: None,
        };
        action.stop(&self.app, binding_id, hotkey_string, operation);
    }
}

/// Serialises all transcription lifecycle events through a single thread
/// to eliminate race conditions between keyboard shortcuts, signals, and
/// the async transcribe-paste pipeline.
pub struct TranscriptionCoordinator {
    tx: Sender<Command>,
    shutdown_drain: Arc<ShutdownDrain>,
}

/// Returns whether `id` names a dictation shortcut driven by the gesture machine.
pub fn is_transcribe_binding(id: &str) -> bool {
    id == "transcribe" || id == crate::actions::RAW_BINDING_ID
}

impl TranscriptionCoordinator {
    pub fn new(app: AppHandle) -> Self {
        let (tx, rx) = mpsc::channel();
        let shutdown_drain = Arc::new(ShutdownDrain::new());
        let worker = Worker {
            app,
            shutdown_drain: Arc::clone(&shutdown_drain),
            stage: Stage::Idle,
            gesture: Gesture::Idle,
            pending_start: None,
            next_operation_id: 1,
            last_press: None,
        };

        thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker.run(rx)));
            if let Err(e) = result {
                error!("Transcription coordinator panicked: {e:?}");
            } else {
                debug!("Transcription coordinator exited");
            }
        });

        Self { tx, shutdown_drain }
    }

    fn send(&self, command: Command) {
        if self.shutdown_drain.is_closing() {
            debug!("Ignoring transcription input while the application is closing");
            return;
        }
        if self.tx.send(command).is_err() {
            warn!("Transcription coordinator channel closed");
        }
    }

    /// Forwards a press or release of the recording shortcut.
    pub fn send_key(&self, binding_id: &str, hotkey_string: &str, is_pressed: bool) {
        self.send(Command::Key {
            binding_id: binding_id.to_string(),
            hotkey_string: hotkey_string.to_string(),
            key: if is_pressed { Key::Press } else { Key::Release },
            at: Instant::now(),
        });
    }

    /// Starts a hands-free recording, or stops the current one, for the CLI
    /// and SIGUSR2.
    pub fn send_toggle(&self, binding_id: &str, source: &str) {
        self.send(Command::Toggle {
            binding_id: binding_id.to_string(),
            hotkey_string: source.to_string(),
        });
    }

    /// Queue a local cancellation after any earlier lifecycle event.
    ///
    /// The coordinator supplies the authoritative stage to the cancellation
    /// helper, so it cannot mistake an asynchronously stopping recording for
    /// a fresh Recording stage.
    pub fn send_cancel(&self) {
        if queue_local_cancel(&self.tx).is_err() {
            warn!("Transcription coordinator channel closed");
        }
    }

    /// Queue a cancellation from the cancel shortcut (Escape by default).
    /// Long dictations ask once on the overlay before cancelling.
    pub fn send_cancel_shortcut(&self) {
        if queue_cancel_shortcut(&self.tx, Instant::now()).is_err() {
            warn!("Transcription coordinator channel closed");
        }
    }

    /// Queues a remote cancellation behind remote transcription inputs. Unlike
    /// a local cancel shortcut, this must wait for an earlier remote toggle to
    /// reach the audio manager before it checks whether recording is active.
    pub fn send_remote_cancel(&self) {
        if self.tx.send(Command::RemoteCancel).is_err() {
            warn!("Transcription coordinator channel closed");
        }
    }

    pub fn send_paste_history(&self) {
        self.send(Command::PasteHistory);
    }

    pub fn send_paste_last(&self) {
        self.send(Command::PasteLast);
    }

    pub fn send_paste_meeting(&self) {
        self.send(Command::PasteMeeting);
    }

    pub fn send_restore_cancelled(&self) {
        self.send(Command::RestoreCancelled);
    }

    pub fn notify_processing_finished(&self, id: OperationId) {
        if self.tx.send(Command::ProcessingFinished(id)).is_err() {
            warn!("Transcription coordinator channel closed");
        }
    }

    /// Starts a bounded foreground drain before application exit. The first
    /// request sends cancellation through the same serialized lifecycle; a
    /// second ExitRequested event is allowed only after the receipt arrives or
    /// the bounded timeout expires.
    pub fn begin_shutdown(&self, app: AppHandle) {
        if !self.shutdown_drain.begin() {
            return;
        }
        // The cancel below makes pipelines unwind, and none may keep its
        // audio for a Restore the quit would never offer.
        crate::recently_cancelled::close(&app);
        if self.tx.send(Command::Shutdown).is_err() {
            self.shutdown_drain.finish();
        }

        // Signal real transports before waiting for the last keyboard receipt.
        // This call only flips an atomic and snapshots a short registry.
        if let Some(manager) =
            app.try_state::<Arc<crate::managers::transcription::TranscriptionManager>>()
        {
            manager.shutdown();
        }

        let shutdown_drain = Arc::clone(&self.shutdown_drain);
        thread::spawn(move || {
            if !shutdown_drain.wait_bounded(QUIT_DRAIN_TIMEOUT) {
                warn!("Timed out waiting for the foreground paste release during shutdown");
            }
            // A refresh request times out on its own within this.
            if !crate::codex_auth::wait_for_refreshes(crate::codex_auth::REFRESH_TIMEOUT) {
                warn!("Timed out waiting for a Codex token refresh during shutdown");
            }
            shutdown_drain.permit_exit();
            app.exit(0);
        });
    }

    pub fn allows_exit(&self) -> bool {
        self.shutdown_drain.allow_exit()
    }
}

fn start(
    app: &AppHandle,
    stage: &mut Stage,
    binding_id: &str,
    hotkey_string: &str,
) -> Option<PendingStart> {
    let Some(action) = ACTION_MAP.get(binding_id) else {
        warn!("No action in ACTION_MAP for '{binding_id}'");
        return None;
    };
    action.start(app, binding_id, hotkey_string);
    let audio = app.try_state::<Arc<AudioRecordingManager>>()?;
    if audio.is_recording_started() {
        let started_at = Instant::now();
        *stage = Stage::Recording(ActiveRecording {
            binding_id: binding_id.to_string(),
            hotkey_string: hotkey_string.to_string(),
            started_at,
            deadline: started_at + MAX_RECORDING_DURATION,
            limit_warned: false,
            cancel_confirm: None,
        });
        None
    } else if audio.is_stopping() {
        debug!("Deferring start for '{binding_id}' until prior stop completes");
        Some(PendingStart {
            binding_id: binding_id.to_string(),
            hotkey_string: hotkey_string.to_string(),
            deadline: Instant::now() + START_RETRY_DELAY,
        })
    } else {
        debug!("Start for '{binding_id}' did not begin recording; staying idle");
        None
    }
}

#[cfg(test)]
mod tests;
