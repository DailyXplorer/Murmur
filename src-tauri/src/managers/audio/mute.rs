use crate::meetings::capture::route::OutputRoute;
use crate::meetings::capture::system::output_route_facts;
use crate::settings::get_settings;
use log::debug;

use super::*;

#[cfg(target_os = "macos")]
mod core_audio;

/// Mutes or unmutes `output`, the default one without a name.
#[cfg(target_os = "windows")]
fn set_mute(output: Option<&str>, mute: bool) {
    if let Some(volume) = output_device::volume(output) {
        // SAFETY: a plain call on a live COM interface.
        let _ = unsafe { volume.SetMute(mute, std::ptr::null()) };
    }
}

/// Reads the mute state of `output`, mirroring `set_mute`. `None` when Windows
/// has no such device.
#[cfg(target_os = "windows")]
fn get_mute(output: Option<&str>) -> Option<bool> {
    let volume = output_device::volume(output)?;
    // SAFETY: a plain call on a live COM interface.
    unsafe { volume.GetMute() }
        .ok()
        .map(|muted| muted.as_bool())
}

/// Mutes or unmutes `output`, the default one without a name. Core Audio
/// first, `osascript` for an output Core Audio cannot mute (no settable mute,
/// or a failed call), as long as it is the default one.
#[cfg(target_os = "macos")]
fn set_mute(output: Option<&str>, mute: bool) {
    let done =
        output_device::device(output).is_some_and(|device| core_audio::set_muted(device, mute));
    if !done && output_device::is_default(output) {
        debug!("Mute: Core Audio could not set it, asking osascript");
        set_mute_with_osascript(mute);
    }
}

#[cfg(target_os = "macos")]
fn set_mute_with_osascript(mute: bool) {
    use std::process::Command;
    let script = format!(
        "set volume output muted {}",
        if mute { "true" } else { "false" }
    );
    let _ = Command::new("osascript").args(["-e", &script]).output();
}

/// Reads the mute state of `output`, mirroring `set_mute`.
///
/// Returns `Some(true)`/`Some(false)` when the state could be determined, or
/// `None` when Core Audio cannot tell and `osascript` is missing or returns an
/// error. Callers treat `None` as "unknown" and fall back to unmuting on stop,
/// so we never strand the user's audio muted.
#[cfg(target_os = "macos")]
pub(super) fn get_mute(output: Option<&str>) -> Option<bool> {
    output_device::device(output)
        .and_then(core_audio::muted)
        .or_else(|| {
            output_device::is_default(output)
                .then(get_mute_with_osascript)
                .flatten()
        })
}

#[cfg(target_os = "macos")]
fn get_mute_with_osascript() -> Option<bool> {
    use std::process::Command;

    let out = Command::new("osascript")
        .args(["-e", "output muted of (get volume settings)"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    match String::from_utf8_lossy(&out.stdout).trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// An output a dictation muted, and how it was before.
#[derive(Debug)]
pub(super) struct MutedOutput {
    /// `None` when the output could not be named: the default one, then.
    pub(super) output: Option<String>,
    pub(super) prev_muted: Option<bool>,
}

/// Mutes the default output for a dictation. The output is named first, so the
/// state read, the mute and the later unmute are those of one device.
fn mute_output() -> MutedOutput {
    let output = output_device::default_output();
    let prev_muted = get_mute(output.as_deref());
    set_mute(output.as_deref(), true);
    MutedOutput { output, prev_muted }
}

/// Takes our forced mute back from the output that got it, which may no longer
/// be the default one. We only ever need to unmute — and only when the output
/// was NOT already muted beforehand. If the prior state was muted, we leave it
/// muted (the user's own state). If it's unknown (`None`), we default to
/// unmuting so audio is never left stranded muted by us. An output that is
/// gone by now cannot be unmuted: it keeps the mute if the system kept it.
pub(super) fn restore_mute(muted: MutedOutput) {
    if muted.prev_muted != Some(true) {
        set_mute(muted.output.as_deref(), false);
    }
}

/// Whether a recording mutes an output on `route`. Headphones are left alone:
/// the microphone cannot hear what they play, so muting would only cut off
/// what the user is listening to. An output that cannot be placed (an Intel
/// Mac, a virtual device) counts as speakers, as before routes were read.
pub(super) fn mutes(route: OutputRoute) -> bool {
    route != OutputRoute::Headphones
}

/// Tracks our forced "mute while recording" so we can restore the user's audio
/// exactly as it was.
#[derive(Debug, Default)]
pub(super) struct MuteState {
    /// Set while our mute is active.
    pub(super) muted: Option<MutedOutput>,
    /// Murmur is quitting: no recording mutes any more, as a mute applied
    /// now would outlive the process.
    pub(super) quitting: bool,
}

impl MuteState {
    /// Mutes for a recording that is still `current`. Callers decide
    /// `current` under the mute lock, so a cancel or stop that invalidated the
    /// recording and then released the mute cannot be followed by a late mute.
    pub(super) fn engage(&mut self, current: bool, mute_output: impl FnOnce() -> MutedOutput) {
        // A duplicate apply must not re-snapshot our own forced mute as the
        // user's state, or release would leave audio muted.
        if !current || self.muted.is_some() || self.quitting {
            return;
        }
        let muted = mute_output();
        debug!("Mute applied (prev_muted={:?})", muted.prev_muted);
        self.muted = Some(muted);
    }

    pub(super) fn release(&mut self, restore_output: impl FnOnce(MutedOutput)) {
        if let Some(muted) = self.muted.take() {
            debug!("Mute removed (restoring prev_muted={:?})", muted.prev_muted);
            restore_output(muted);
        }
    }

    pub(super) fn release_for_good(&mut self, restore_output: impl FnOnce(MutedOutput)) {
        self.release(restore_output);
        self.quitting = true;
    }
}

impl AudioRecordingManager {
    /// Applies mute if mute_while_recording is enabled, the output is not
    /// headphones, the stream is open and the recording that became ready at
    /// `readiness_generation` is still current. Snapshots the output's prior
    /// mute state first so `remove_mute` can restore it instead of
    /// unconditionally unmuting. The output is read once, here: headphones
    /// unplugged during a dictation leave the rest of it unmuted.
    pub fn apply_mute(&self, readiness_generation: u64) {
        let settings = get_settings(&self.app_handle);
        if !settings.mute_while_recording {
            return;
        }
        if !mutes(OutputRoute::of(output_route_facts())) {
            debug!("Mute skipped: the output is headphones");
            return;
        }

        // Lock order: is_open before mute_state (matches stop_microphone_stream).
        let is_open = self.is_open.lock().unwrap();
        let mut mute_guard = self.mute_state.lock().unwrap();
        let current = *is_open && self.is_recording_readiness_current(readiness_generation);
        mute_guard.engage(current, mute_output);
    }

    /// Removes mute if it was applied, restoring the output's prior mute state
    /// (an output already muted before recording stays muted).
    pub fn remove_mute(&self) {
        self.mute_state.lock().unwrap().release(restore_mute);
    }

    /// Removes mute as Murmur quits, and refuses it to every later recording:
    /// one may still start, and become ready, before the process ends.
    pub fn remove_mute_for_good(&self) {
        self.mute_state
            .lock()
            .unwrap()
            .release_for_good(restore_mute);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
