use crate::settings::{get_settings, MediaBehavior};
use log::debug;
use std::sync::atomic::Ordering;
#[cfg(any(target_os = "macos", test))]
use std::time::Duration;
#[cfg(target_os = "macos")]
use std::time::Instant;

use super::*;

#[cfg(target_os = "macos")]
mod macos;

/// Fraction of the current output volume kept while dictating in
/// `MediaBehavior::LowerVolume` mode.
const DUCK_FACTOR: f32 = 0.2;
/// Volumes at or below this are already effectively silent, so lowering them
/// would have no audible effect.
const MIN_LOWERABLE_VOLUME: f32 = 0.01;
/// Tolerance when checking whether the user moved the volume away from our
/// lowered level during a dictation. Accounts for Core Audio / osascript
/// rounding.
const VOLUME_CHANGE_TOLERANCE: f32 = 0.03;
/// Minimum time after pausing before checking whether an active Core Audio
/// output process actually stopped. A quick cancel waits out the rest of it
/// (off the caller's thread) so a player that is still tearing down its stream
/// is resumed, and nothing is resumed when nothing stopped.
#[cfg(any(target_os = "macos", test))]
const MIN_STOP_OBSERVE_DELAY: Duration = Duration::from_millis(500);

/// How playback was detected before Murmur sent a pause command.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PlaybackProbe {
    /// macOS 14+: non-Murmur media PIDs that had `kAudioProcessPropertyIsRunningOutput == 1`.
    Processes(Vec<u32>),
    /// Pre-macOS 14 fallback: MediaRemote reported Now Playing was active.
    NowPlaying,
}

#[derive(Debug, Clone)]
pub(super) struct PausedMedia {
    #[cfg(target_os = "macos")]
    pub(super) probe: PlaybackProbe,
    #[cfg(target_os = "macos")]
    pub(super) paused_at: Instant,
}

#[derive(Debug, Clone)]
enum ActiveMedia {
    Paused(PausedMedia),
    LoweredVolume {
        /// The output that was lowered, which may stop being the default one
        /// before it is restored. `None` when it could not be named.
        output: Option<String>,
        previous: f32,
        applied: f32,
    },
}

pub(super) trait MediaBackend {
    fn pause_if_playing(&self) -> Option<PausedMedia>;
    fn resume(&self, paused: &PausedMedia);
    /// The default output now, by the name the volume functions take. They act
    /// on the default output when given none.
    fn default_output(&self) -> Option<String>;
    fn read_volume(&self, output: Option<&str>) -> Option<f32>;
    fn set_volume(&self, output: Option<&str>, volume: f32) -> bool;
}

/// Computes the lowered volume for `previous`, or `None` when the output is
/// already silent or unreadable.
pub(super) fn lowered_volume(previous: f32) -> Option<f32> {
    if !previous.is_finite() || previous <= MIN_LOWERABLE_VOLUME {
        return None;
    }
    let clamped = previous.clamp(0.0, 1.0);
    Some((clamped * DUCK_FACTOR).clamp(0.0, clamped))
}

/// Whether restoring `previous` volume is safe: true when the current volume
/// is still near what Murmur set (or could not be read), false when the user
/// adjusted the volume themselves during the dictation.
pub(super) fn should_restore_volume(current: Option<f32>, applied: f32) -> bool {
    match current {
        Some(now) if now.is_finite() => (now - applied).abs() <= VOLUME_CHANGE_TOLERANCE,
        _ => true,
    }
}

/// Decides whether Murmur should send Play when releasing a pause detected via
/// Core Audio output processes.
///
/// Resume only if at least one PID that was outputting when we paused is no
/// longer outputting: Play is never sent unless Pause visibly stopped
/// something. If every PID kept outputting, nothing was playing (a silent
/// process holding an output open, such as a web view), the app ignored Pause
/// (a game), or the user already resumed playback. The caller reads
/// `after_pids` no earlier than `MIN_STOP_OBSERVE_DELAY` after the pause
/// (`resume_wait`), since a player can take that long to tear down its stream.
/// How long to wait before reading the output processes after a pause, so a
/// quick cancel does not read them before the player stopped.
#[cfg(any(target_os = "macos", test))]
pub(super) fn resume_wait(elapsed: Duration) -> Duration {
    MIN_STOP_OBSERVE_DELAY.saturating_sub(elapsed)
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn should_resume_after_pause(before_pids: &[u32], after_pids: Option<&[u32]>) -> bool {
    match after_pids {
        Some(after) => before_pids.iter().any(|pid| !after.contains(pid)),
        None => true,
    }
}

/// System sound daemons and call apps whose active audio output must not be
/// treated as pausable media playback.
#[cfg(any(target_os = "macos", test))]
const IGNORED_OUTPUT_BUNDLES: &[&str] = &[
    "systemsoundserverd",
    "com.apple.PowerChime",
    "com.apple.Siri",
    "com.apple.SiriNCService",
    "com.apple.assistantd",
    "com.apple.CoreSpeech",
    "com.apple.TelephonyUtilities",
    "com.apple.avconferenced",
    "com.apple.FaceTime",
    "us.zoom.xos",
    "com.microsoft.teams",
    "com.microsoft.teams2",
    "com.tinyspeck.slackmacgap",
    "Cisco-Systems.Spark",
    "com.webex.meetingmanager",
    "com.cisco.webexmeetingsapp",
    "com.hnc.Discord",
];

#[cfg(any(target_os = "macos", test))]
fn matches_bundle_prefix(bundle_id: &str, prefix: &str) -> bool {
    bundle_id.len() >= prefix.len()
        && bundle_id.is_char_boundary(prefix.len())
        && bundle_id[..prefix.len()].eq_ignore_ascii_case(prefix)
        && matches!(bundle_id.as_bytes().get(prefix.len()), None | Some(b'.'))
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn is_ignored_output_process(bundle_id: &str) -> bool {
    !bundle_id.is_empty()
        && IGNORED_OUTPUT_BUNDLES
            .iter()
            .any(|prefix| matches_bundle_prefix(bundle_id, prefix))
}

/// Tracks media paused or volume lowered by Murmur for the active dictation so
/// we restore only what Murmur itself changed, and only for the dictation that
/// owns the hold.
#[derive(Debug, Default)]
pub(super) struct MediaState {
    active: Option<(u64, ActiveMedia)>,
    /// Murmur is quitting: no later recording may pause or lower media, as it
    /// would outlive the process.
    quitting: bool,
}

impl MediaState {
    pub(super) fn engage(
        &mut self,
        current: bool,
        session: u64,
        mode: MediaBehavior,
        meeting_recording: bool,
        backend: &impl MediaBackend,
    ) {
        if !current || meeting_recording || self.quitting || self.active.is_some() {
            return;
        }
        match mode {
            MediaBehavior::Off => {}
            MediaBehavior::Pause => {
                if let Some(paused) = backend.pause_if_playing() {
                    debug!("Media paused for dictation session {session}");
                    self.active = Some((session, ActiveMedia::Paused(paused)));
                }
            }
            MediaBehavior::LowerVolume => {
                let output = backend.default_output();
                let Some(previous) = backend.read_volume(output.as_deref()) else {
                    return;
                };
                let Some(applied) = lowered_volume(previous) else {
                    return;
                };
                if backend.set_volume(output.as_deref(), applied) {
                    debug!(
                        "Output volume lowered for dictation session {session} ({previous:.2} -> {applied:.2})"
                    );
                    self.active = Some((
                        session,
                        ActiveMedia::LoweredVolume {
                            output,
                            previous,
                            applied,
                        },
                    ));
                }
            }
        }
    }

    pub(super) fn release(&mut self, backend: &impl MediaBackend) {
        if let Some((session, active)) = self.active.take() {
            restore_active(session, active, backend);
        }
    }

    pub(super) fn release_if_owner(&mut self, session: u64, backend: &impl MediaBackend) {
        if matches!(self.active, Some((owner, _)) if owner == session) {
            self.release(backend);
        }
    }

    pub(super) fn release_for_good(&mut self, backend: &impl MediaBackend) {
        self.release(backend);
        self.quitting = true;
    }
}

fn restore_active(session: u64, active: ActiveMedia, backend: &impl MediaBackend) {
    match active {
        ActiveMedia::Paused(paused) => {
            backend.resume(&paused);
            debug!("Media pause released for dictation session {session}");
        }
        ActiveMedia::LoweredVolume {
            output,
            previous,
            applied,
        } => {
            let current = backend.read_volume(output.as_deref());
            if should_restore_volume(current, applied) {
                let restored = backend.set_volume(output.as_deref(), previous);
                debug!(
                    "Output volume restored for dictation session {session} (to {previous:.2}): {restored}"
                );
            } else {
                debug!(
                    "Output volume left at user's level for dictation session {session} (current={current:?}, applied={applied:.2})"
                );
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn platform_backend() -> macos::MacosMedia {
    macos::MacosMedia
}

#[cfg(target_os = "windows")]
struct WindowsNoopMedia;

#[cfg(target_os = "windows")]
impl MediaBackend for WindowsNoopMedia {
    fn pause_if_playing(&self) -> Option<PausedMedia> {
        None
    }

    fn resume(&self, _paused: &PausedMedia) {}

    fn default_output(&self) -> Option<String> {
        None
    }

    fn read_volume(&self, _output: Option<&str>) -> Option<f32> {
        None
    }

    fn set_volume(&self, _output: Option<&str>, _volume: f32) -> bool {
        false
    }
}

#[cfg(target_os = "windows")]
fn platform_backend() -> WindowsNoopMedia {
    WindowsNoopMedia
}

impl AudioRecordingManager {
    /// Pauses playing media or lowers output volume according to
    /// `media_during_dictation`, when the stream is open, `readiness_generation`
    /// is still current, and no meeting is recording.
    pub fn apply_media(&self, readiness_generation: u64) {
        let mode = get_settings(&self.app_handle).media_during_dictation;
        if mode == MediaBehavior::Off {
            return;
        }
        let meeting_recording = crate::meetings::is_recording(&self.app_handle);
        if meeting_recording {
            debug!("Media pause/duck skipped: a meeting is recording");
            return;
        }

        // Lock order: is_open before media_state (matches mute_state).
        let is_open = self.is_open.lock().unwrap();
        let mut media_guard = self.media_state.lock().unwrap();
        let current = *is_open && self.is_recording_readiness_current(readiness_generation);
        let session = self.recording_session.load(Ordering::Acquire);
        let backend = platform_backend();
        media_guard.engage(current, session, mode, meeting_recording, &backend);
    }

    /// Restores any media paused or volume lowered by Murmur, regardless of
    /// owner (used on cancel and when a meeting recording starts).
    pub fn restore_media(&self) {
        let backend = platform_backend();
        self.media_state.lock().unwrap().release(&backend);
    }

    /// Restores media only if `session` still owns the active hold, so a late
    /// cleanup of a cancelled dictation cannot undo a newer dictation's hold.
    pub fn restore_media_for(&self, session: u64) {
        let backend = platform_backend();
        self.media_state
            .lock()
            .unwrap()
            .release_if_owner(session, &backend);
    }

    /// Restores media as Murmur quits and refuses every later dictation.
    pub fn restore_media_for_good(&self) {
        let backend = platform_backend();
        self.media_state.lock().unwrap().release_for_good(&backend);
    }
}

#[cfg(test)]
mod tests;
