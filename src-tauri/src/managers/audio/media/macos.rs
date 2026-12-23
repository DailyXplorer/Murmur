//! macOS media pause/resume and output volume lowering for dictation.
//!
//! - Pause/resume uses `MediaRemote`'s explicit `kMRPause` / `kMRPlay`
//!   commands (never toggle). On macOS 14+, playback detection reads Core
//!   Audio's per-process `kAudioProcessPropertyIsRunningOutput` (public API,
//!   works on macOS 15.4+ where `MRMediaRemoteGetNowPlayingApplicationIsPlaying`
//!   is restricted to Apple platform binaries). On macOS 11-13, where the
//!   process list does not exist, it falls back to
//!   `MRMediaRemoteGetNowPlayingApplicationIsPlaying`.
//! - Volume lowering reads and sets `kAudioHardwareServiceDeviceProperty_VirtualMainVolume`
//!   through Core Audio HAL (no extra permissions, preserves Bluetooth headset
//!   profiles), falling back to `osascript` for outputs without virtual main
//!   volume.

use block2::RcBlock;
use core_foundation::base::TCFType;
use core_foundation::string::{CFString, CFStringRef};
use log::debug;
use std::ffi::{c_char, c_void, CStr};
use std::mem::{size_of, transmute};
use std::process::Command;
use std::ptr;
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

use super::super::output_device::{self, AudioObjectId};
use super::{
    is_ignored_output_process, resume_wait, should_resume_after_pause, MediaBackend, PausedMedia,
    PlaybackProbe,
};
use std::sync::atomic::{AtomicU64, Ordering};

/// Counts the pauses Murmur sent, so a delayed resume check that a newer pause
/// overtook does nothing.
static PAUSE_GENERATION: AtomicU64 = AtomicU64::new(0);

const SYSTEM_OBJECT: AudioObjectId = 1;
const UNKNOWN_OBJECT: AudioObjectId = 0;
const NO_ERROR: i32 = 0;

/// `MRMediaRemoteCommand` values.
const MR_PLAY: u32 = 0;
const MR_PAUSE: u32 = 1;
/// `QOS_CLASS_USER_INITIATED` for `dispatch_get_global_queue`.
const QOS_CLASS_USER_INITIATED: isize = 0x19;
const MR_QUERY_TIMEOUT: Duration = Duration::from_millis(250);

#[repr(C)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

const fn four_cc(code: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*code)
}

/// `kAudioHardwareServiceDeviceProperty_VirtualMainVolume`, output scope.
const VIRTUAL_MAIN_VOLUME: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"vmvc"),
    scope: four_cc(b"outp"),
    element: 0,
};

/// `kAudioHardwarePropertyProcessObjectList`, global scope (macOS 14+).
const PROCESS_OBJECT_LIST: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"prs#"),
    scope: four_cc(b"glob"),
    element: 0,
};

/// `kAudioProcessPropertyPID`, global scope (macOS 14+).
const PROCESS_PID: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"ppid"),
    scope: four_cc(b"glob"),
    element: 0,
};

/// `kAudioProcessPropertyBundleID`, global scope (macOS 14+).
const PROCESS_BUNDLE_ID: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"pbid"),
    scope: four_cc(b"glob"),
    element: 0,
};

/// `kAudioProcessPropertyIsRunningOutput`, global scope (macOS 14+).
const PROCESS_IS_RUNNING_OUTPUT: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"piro"),
    scope: four_cc(b"glob"),
    element: 0,
};

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectHasProperty(
        object: AudioObjectId,
        address: *const AudioObjectPropertyAddress,
    ) -> u8;
    fn AudioObjectIsPropertySettable(
        object: AudioObjectId,
        address: *const AudioObjectPropertyAddress,
        settable: *mut u8,
    ) -> i32;
    fn AudioObjectGetPropertyDataSize(
        object: AudioObjectId,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        object: AudioObjectId,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        object: AudioObjectId,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> i32;
}

extern "C" {
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *const c_void;
}

type SendCommandFn = unsafe extern "C" fn(u32, *const c_void) -> u8;
type GetIsPlayingFn = unsafe extern "C" fn(*const c_void, *const c_void);

struct MediaRemoteFns {
    send_command: Option<SendCommandFn>,
    get_is_playing: Option<GetIsPlayingFn>,
}

// SAFETY: The resolved function pointers live in the system MediaRemote image
// kept open for the lifetime of the process.
unsafe impl Send for MediaRemoteFns {}
unsafe impl Sync for MediaRemoteFns {}

fn media_remote() -> &'static MediaRemoteFns {
    static LOADED: OnceLock<MediaRemoteFns> = OnceLock::new();
    LOADED.get_or_init(|| {
        const PATH: &CStr = c"/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote";
        // SAFETY: `PATH` is a NUL-terminated static string; handle stays open
        // for the process lifetime so resolved symbols remain valid.
        let handle = unsafe { libc::dlopen(PATH.as_ptr().cast::<c_char>(), libc::RTLD_LAZY) };
        if handle.is_null() {
            debug!("MediaRemote framework unavailable");
            return MediaRemoteFns {
                send_command: None,
                get_is_playing: None,
            };
        }
        // SAFETY: `dlsym` returns either NULL or the function pointer for the
        // named C symbol inside `MediaRemote`.
        let send_command = unsafe {
            let sym = libc::dlsym(handle, c"MRMediaRemoteSendCommand".as_ptr().cast());
            (!sym.is_null()).then(|| transmute::<*mut c_void, SendCommandFn>(sym))
        };
        let get_is_playing = unsafe {
            let sym = libc::dlsym(
                handle,
                c"MRMediaRemoteGetNowPlayingApplicationIsPlaying"
                    .as_ptr()
                    .cast(),
            );
            (!sym.is_null()).then(|| transmute::<*mut c_void, GetIsPlayingFn>(sym))
        };
        MediaRemoteFns {
            send_command,
            get_is_playing,
        }
    })
}

fn send_media_command(command: u32) -> bool {
    let Some(send) = media_remote().send_command else {
        return false;
    };
    // SAFETY: `MRMediaRemoteSendCommand` accepts a command code and a nullable
    // userInfo dictionary pointer.
    unsafe { send(command, ptr::null()) != 0 }
}

/// Pre-macOS 14 fallback: queries `MRMediaRemoteGetNowPlayingApplicationIsPlaying`.
fn media_remote_is_playing() -> Option<bool> {
    let get_is_playing = media_remote().get_is_playing?;
    let (tx, rx) = mpsc::channel::<bool>();
    let block = RcBlock::new(move |is_playing: u8| {
        let _ = tx.send(is_playing != 0);
    });
    // SAFETY: `dispatch_get_global_queue` returns a global system queue;
    // `RcBlock::as_ptr` is a valid Objective-C block matching `void (^)(Boolean)`.
    unsafe {
        let queue = dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0);
        get_is_playing(queue, RcBlock::as_ptr(&block).cast());
    }
    rx.recv_timeout(MR_QUERY_TIMEOUT).ok()
}

fn read_u32(object: AudioObjectId, address: &AudioObjectPropertyAddress) -> Option<u32> {
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `address`, `size` and `value` outlive the call.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            address,
            0,
            ptr::null(),
            &mut size,
            ptr::from_mut(&mut value).cast(),
        )
    };
    (status == NO_ERROR && size == size_of::<u32>() as u32).then_some(value)
}

fn read_i32(object: AudioObjectId, address: &AudioObjectPropertyAddress) -> Option<i32> {
    let mut value: i32 = 0;
    let mut size = size_of::<i32>() as u32;
    // SAFETY: `address`, `size` and `value` outlive the call.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            address,
            0,
            ptr::null(),
            &mut size,
            ptr::from_mut(&mut value).cast(),
        )
    };
    (status == NO_ERROR && size == size_of::<i32>() as u32).then_some(value)
}

fn read_f32(object: AudioObjectId, address: &AudioObjectPropertyAddress) -> Option<f32> {
    let mut value: f32 = 0.0;
    let mut size = size_of::<f32>() as u32;
    // SAFETY: `address`, `size` and `value` outlive the call.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            address,
            0,
            ptr::null(),
            &mut size,
            ptr::from_mut(&mut value).cast(),
        )
    };
    (status == NO_ERROR && size == size_of::<f32>() as u32).then_some(value)
}

fn read_bundle_id(object: AudioObjectId) -> Option<String> {
    let mut raw: CFStringRef = ptr::null();
    let mut size = size_of::<CFStringRef>() as u32;
    // SAFETY: `PROCESS_BUNDLE_ID` returns a retained `CFStringRef` following
    // Core Audio's Create Rule; `wrap_under_create_rule` releases it on drop.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &PROCESS_BUNDLE_ID,
            0,
            ptr::null(),
            &mut size,
            ptr::from_mut(&mut raw).cast(),
        )
    };
    if status != NO_ERROR || raw.is_null() {
        return None;
    }
    let string = unsafe { CFString::wrap_under_create_rule(raw) };
    Some(string.to_string())
}

/// PIDs of non-Murmur media processes currently outputting audio, via macOS 14+
/// Core Audio. Returns `None` on macOS versions without the process object list.
fn running_output_pids() -> Option<Vec<u32>> {
    // SAFETY: `PROCESS_OBJECT_LIST` is a static constant.
    if unsafe { AudioObjectHasProperty(SYSTEM_OBJECT, &PROCESS_OBJECT_LIST) } == 0 {
        return None;
    }
    let mut size: u32 = 0;
    // SAFETY: writes only into `size`.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            SYSTEM_OBJECT,
            &PROCESS_OBJECT_LIST,
            0,
            ptr::null(),
            &mut size,
        )
    };
    if status != NO_ERROR {
        return None;
    }
    let count = size as usize / size_of::<AudioObjectId>();
    if count == 0 {
        return Some(Vec::new());
    }
    let mut objects = vec![UNKNOWN_OBJECT; count];
    // SAFETY: `objects` has capacity for `size` bytes.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &PROCESS_OBJECT_LIST,
            0,
            ptr::null(),
            &mut size,
            objects.as_mut_ptr().cast(),
        )
    };
    if status != NO_ERROR {
        return None;
    }
    objects.truncate(size as usize / size_of::<AudioObjectId>());

    let own_pid = std::process::id();
    let mut pids = Vec::new();
    for object in objects {
        if read_u32(object, &PROCESS_IS_RUNNING_OUTPUT) != Some(1) {
            continue;
        }
        let Some(pid) = read_i32(object, &PROCESS_PID).and_then(|p| u32::try_from(p).ok()) else {
            continue;
        };
        if pid == 0 || pid == own_pid {
            continue;
        }
        let bundle_id = read_bundle_id(object).unwrap_or_default();
        if is_ignored_output_process(&bundle_id) {
            continue;
        }
        pids.push(pid);
    }
    Some(pids)
}

fn output_with_volume(output: Option<&str>) -> Option<AudioObjectId> {
    let device = output_device::device(output)?;
    // SAFETY: `VIRTUAL_MAIN_VOLUME` is a static constant.
    let has_vol = unsafe { AudioObjectHasProperty(device, &VIRTUAL_MAIN_VOLUME) } != 0;
    has_vol.then_some(device)
}

fn core_audio_volume(output: Option<&str>) -> Option<f32> {
    read_f32(output_with_volume(output)?, &VIRTUAL_MAIN_VOLUME)
}

fn set_core_audio_volume(output: Option<&str>, volume: f32) -> bool {
    let Some(device) = output_with_volume(output) else {
        return false;
    };
    let mut settable: u8 = 0;
    // SAFETY: writes one byte into `settable`.
    let status =
        unsafe { AudioObjectIsPropertySettable(device, &VIRTUAL_MAIN_VOLUME, &mut settable) };
    if status != NO_ERROR || settable == 0 {
        return false;
    }
    let clamped = volume.clamp(0.0, 1.0);
    // SAFETY: reads 4 bytes from `clamped`.
    let status = unsafe {
        AudioObjectSetPropertyData(
            device,
            &VIRTUAL_MAIN_VOLUME,
            0,
            ptr::null(),
            size_of::<f32>() as u32,
            ptr::from_ref(&clamped).cast(),
        )
    };
    status == NO_ERROR
}

fn osascript_volume() -> Option<f32> {
    let out = Command::new("osascript")
        .args(["-e", "output volume of (get volume settings)"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let percent = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<f32>()
        .ok()?;
    Some((percent / 100.0).clamp(0.0, 1.0))
}

fn set_osascript_volume(volume: f32) -> bool {
    // `set volume output volume` can unmute a muted Mac, so skip the fallback
    // when output is already muted.
    if crate::managers::audio::mute::get_mute(None) == Some(true) {
        return false;
    }
    let percent = (volume.clamp(0.0, 1.0) * 100.0).round() as u32;
    let script = format!("set volume output volume {percent}");
    Command::new("osascript")
        .args(["-e", &script])
        .output()
        .is_ok_and(|out| out.status.success())
}

pub(super) struct MacosMedia;

impl MediaBackend for MacosMedia {
    fn pause_if_playing(&self) -> Option<PausedMedia> {
        let probe = match running_output_pids() {
            Some(pids) if pids.is_empty() => {
                debug!("Media pause skipped: no other media process is outputting audio");
                return None;
            }
            Some(pids) => PlaybackProbe::Processes(pids),
            None => {
                if media_remote_is_playing() != Some(true) {
                    debug!("Media pause skipped: Now Playing is not active");
                    return None;
                }
                PlaybackProbe::NowPlaying
            }
        };

        if !send_media_command(MR_PAUSE) {
            debug!("MediaRemote pause command failed");
            return None;
        }
        PAUSE_GENERATION.fetch_add(1, Ordering::SeqCst);
        Some(PausedMedia {
            probe,
            paused_at: Instant::now(),
        })
    }

    fn resume(&self, paused: &PausedMedia) {
        let before_pids = match &paused.probe {
            PlaybackProbe::NowPlaying => {
                let _ = send_media_command(MR_PLAY);
                return;
            }
            PlaybackProbe::Processes(pids) => pids.clone(),
        };
        let check = move || {
            let after = running_output_pids();
            if should_resume_after_pause(&before_pids, after.as_deref()) {
                let _ = send_media_command(MR_PLAY);
            } else {
                debug!("Media resume skipped: no output stopped after pause");
            }
        };
        let wait = resume_wait(paused.paused_at.elapsed());
        if wait.is_zero() {
            check();
            return;
        }
        // A quick cancel: read the outputs once the player had time to stop,
        // without holding up the caller.
        let generation = PAUSE_GENERATION.load(Ordering::SeqCst);
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            if PAUSE_GENERATION.load(Ordering::SeqCst) == generation {
                check();
            }
        });
    }

    fn default_output(&self) -> Option<String> {
        output_device::default_output()
    }

    // `osascript` only knows the default output, so it stands in for Core Audio
    // as long as `output` is that one.
    fn read_volume(&self, output: Option<&str>) -> Option<f32> {
        core_audio_volume(output).or_else(|| {
            output_device::is_default(output)
                .then(osascript_volume)
                .flatten()
        })
    }

    fn set_volume(&self, output: Option<&str>, volume: f32) -> bool {
        set_core_audio_volume(output, volume)
            || (output_device::is_default(output) && set_osascript_volume(volume))
    }
}
