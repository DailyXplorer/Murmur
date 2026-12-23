//! Which output a dictation muted or lowered.
//!
//! The default output can change while a dictation records: headphones are
//! plugged in, a speaker is switched off. The mute or the volume must then go
//! back to the output that got it, not to the one that took its place, so it is
//! remembered by an identifier that outlives the change: the UID of a Core
//! Audio device, the endpoint ID on Windows. An object ID or a COM pointer is
//! not one, as it dies with the device. Never log it: it can hold a Bluetooth
//! address.

#[cfg(target_os = "windows")]
pub(super) use endpoint::volume;
#[cfg(target_os = "macos")]
pub(super) use hal::{device, is_default, AudioObjectId};

/// The default output now. `None` when there is none, or it has no identifier.
pub(super) fn default_output() -> Option<String> {
    #[cfg(target_os = "macos")]
    return hal::default_uid();
    #[cfg(target_os = "windows")]
    return endpoint::default_id();
}

#[cfg(target_os = "macos")]
mod hal {
    use core_foundation::base::TCFType;
    use core_foundation::string::{CFString, CFStringRef};
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;

    pub(in crate::managers::audio) type AudioObjectId = u32;

    /// `kAudioObjectSystemObject`.
    const SYSTEM_OBJECT: AudioObjectId = 1;
    /// `kAudioObjectUnknown`: no output device, or no device with that UID.
    const UNKNOWN_OBJECT: AudioObjectId = 0;
    const NO_ERROR: i32 = 0;

    #[repr(C)]
    struct AudioObjectPropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }

    const fn global(selector: &[u8; 4]) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            selector: u32::from_be_bytes(*selector),
            scope: u32::from_be_bytes(*b"glob"),
            element: 0,
        }
    }

    /// `kAudioHardwarePropertyDefaultOutputDevice`.
    const DEFAULT_OUTPUT_DEVICE: AudioObjectPropertyAddress = global(b"dOut");
    /// `kAudioHardwarePropertyTranslateUIDToDevice`.
    const UID_TO_DEVICE: AudioObjectPropertyAddress = global(b"uidd");
    /// `kAudioDevicePropertyDeviceUID`.
    const DEVICE_UID: AudioObjectPropertyAddress = global(b"uid ");

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyData(
            object: AudioObjectId,
            address: *const AudioObjectPropertyAddress,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
    }

    fn default_device() -> Option<AudioObjectId> {
        let mut device = UNKNOWN_OBJECT;
        let mut size = size_of::<AudioObjectId>() as u32;
        // SAFETY: `size` and `device` outlive the call, which writes at most
        // `size` bytes, the size of `device`.
        let status = unsafe {
            AudioObjectGetPropertyData(
                SYSTEM_OBJECT,
                &DEFAULT_OUTPUT_DEVICE,
                0,
                ptr::null(),
                &mut size,
                ptr::from_mut(&mut device).cast(),
            )
        };
        (status == NO_ERROR && device != UNKNOWN_OBJECT).then_some(device)
    }

    pub(super) fn default_uid() -> Option<String> {
        let mut raw: CFStringRef = ptr::null();
        let mut size = size_of::<CFStringRef>() as u32;
        // SAFETY: `size` and `raw` outlive the call, which writes one string
        // reference to `raw`.
        let status = unsafe {
            AudioObjectGetPropertyData(
                default_device()?,
                &DEVICE_UID,
                0,
                ptr::null(),
                &mut size,
                ptr::from_mut(&mut raw).cast(),
            )
        };
        if status != NO_ERROR || raw.is_null() {
            return None;
        }
        // SAFETY: the caller owns the string Core Audio returned.
        Some(unsafe { CFString::wrap_under_create_rule(raw) }.to_string())
    }

    fn device_with_uid(uid: &str) -> Option<AudioObjectId> {
        let uid = CFString::new(uid);
        let raw = uid.as_concrete_TypeRef();
        let mut device = UNKNOWN_OBJECT;
        let mut size = size_of::<AudioObjectId>() as u32;
        // SAFETY: the qualifier is a pointer to the string reference, which
        // `uid` keeps alive; `size` and `device` outlive the call.
        let status = unsafe {
            AudioObjectGetPropertyData(
                SYSTEM_OBJECT,
                &UID_TO_DEVICE,
                size_of::<CFStringRef>() as u32,
                ptr::from_ref(&raw).cast(),
                &mut size,
                ptr::from_mut(&mut device).cast(),
            )
        };
        (status == NO_ERROR && device != UNKNOWN_OBJECT).then_some(device)
    }

    /// The device `output` names, `None` once it is gone. Without a name, the
    /// default output.
    pub(in crate::managers::audio) fn device(output: Option<&str>) -> Option<AudioObjectId> {
        match output {
            Some(uid) => device_with_uid(uid),
            None => default_device(),
        }
    }

    /// Whether `output` is still the default one, the only one `osascript` can
    /// read or change.
    pub(in crate::managers::audio) fn is_default(output: Option<&str>) -> bool {
        output.is_none() || output == default_uid().as_deref()
    }
}

// Not named `windows`: an import could then mean the module or the crate.
#[cfg(target_os = "windows")]
mod endpoint {
    use std::ffi::c_void;
    use windows::core::HSTRING;
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eMultimedia, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    /// The endpoint `output` names, or the default one.
    fn device(output: Option<&str>) -> Option<IMMDevice> {
        // SAFETY: COM calls on this thread; initializing COM again, or in
        // another apartment already chosen by this thread, leaves it usable.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            match output {
                Some(id) => devices.GetDevice(&HSTRING::from(id)),
                None => devices.GetDefaultAudioEndpoint(eRender, eMultimedia),
            }
            .ok()
        }
    }

    pub(super) fn default_id() -> Option<String> {
        let device = device(None)?;
        // SAFETY: GetId returns a CoTaskMem string, freed once read.
        unsafe {
            let id = device.GetId().ok()?;
            let text = id.to_string().ok();
            CoTaskMemFree(Some(id.0.cast_const().cast::<c_void>()));
            text
        }
    }

    /// The volume control of the endpoint `output` names, or of the default one.
    pub(in crate::managers::audio) fn volume(output: Option<&str>) -> Option<IAudioEndpointVolume> {
        // SAFETY: a plain call on a live COM interface.
        unsafe { device(output)?.Activate(CLSCTX_ALL, None) }.ok()
    }
}
