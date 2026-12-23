//! The mute of an output device through the Core Audio HAL. It is
//! the switch `set volume output muted` flips, read and written without the
//! 0.13 s or so an `osascript` process takes to start.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use super::output_device::AudioObjectId;

const NO_ERROR: i32 = 0;

#[repr(C)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

/// `kAudioDevicePropertyMute`, output scope, main element.
const OUTPUT_MUTE: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"mute"),
    scope: four_cc(b"outp"),
    element: 0,
};

const fn four_cc(code: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*code)
}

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

fn read_u32(object: AudioObjectId, address: &AudioObjectPropertyAddress) -> Option<u32> {
    let mut value: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `address`, `size` and `value` outlive the call, which writes at
    // most `size` bytes, the size of `value`.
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

/// Whether `device` has a mute of its own. A display or an aggregate device
/// often has none.
fn has_mute(device: AudioObjectId) -> bool {
    // SAFETY: the address is a constant, which the call only reads.
    unsafe { AudioObjectHasProperty(device, &OUTPUT_MUTE) != 0 }
}

/// Whether `device` is muted. `None` when Core Audio cannot tell.
pub(super) fn muted(device: AudioObjectId) -> Option<bool> {
    if !has_mute(device) {
        return None;
    }
    read_u32(device, &OUTPUT_MUTE).map(|muted| muted != 0)
}

/// Mutes or unmutes `device`. `false` when Core Audio could not.
#[must_use]
pub(super) fn set_muted(device: AudioObjectId, mute: bool) -> bool {
    if !has_mute(device) {
        return false;
    }
    let mut settable: u8 = 0;
    // SAFETY: the address is a constant and `settable` outlives the call,
    // which writes one byte to it.
    let status = unsafe { AudioObjectIsPropertySettable(device, &OUTPUT_MUTE, &mut settable) };
    if status != NO_ERROR || settable == 0 {
        return false;
    }
    let value = u32::from(mute);
    // SAFETY: `value` outlives the call, which reads the four bytes it is
    // told about.
    let status = unsafe {
        AudioObjectSetPropertyData(
            device,
            &OUTPUT_MUTE,
            0,
            ptr::null(),
            size_of::<u32>() as u32,
            ptr::from_ref(&value).cast(),
        )
    };
    status == NO_ERROR
}
