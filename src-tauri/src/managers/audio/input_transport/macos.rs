//! Core Audio HAL queries for macOS input device transport types. Runs on both
//! Apple silicon and Intel Macs without opening any audio stream.

use core_foundation::base::TCFType;
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use super::{
    classify_coreaudio_transport, four_cc, BluetoothDefault, InputCandidate, InputTransport,
};

type AudioObjectId = u32;

/// `kAudioObjectSystemObject`.
const SYSTEM_OBJECT: AudioObjectId = 1;
/// `kAudioObjectUnknown`.
const UNKNOWN_OBJECT: AudioObjectId = 0;
const NO_ERROR: i32 = 0;

#[repr(C)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

/// `kAudioHardwarePropertyDefaultInputDevice`, global scope, main element.
const DEFAULT_INPUT_DEVICE: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"dIn "),
    scope: four_cc(b"glob"),
    element: 0,
};

/// `kAudioHardwarePropertyDevices`, global scope, main element.
const HARDWARE_DEVICES: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"dev#"),
    scope: four_cc(b"glob"),
    element: 0,
};

/// `kAudioDevicePropertyTransportType`, global scope, main element.
const TRANSPORT_TYPE: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"tran"),
    scope: four_cc(b"glob"),
    element: 0,
};

/// `kAudioDevicePropertyStreams`, input scope, main element.
const INPUT_STREAMS: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"stm#"),
    scope: four_cc(b"inpt"),
    element: 0,
};

/// `kAudioDevicePropertyDeviceIsAlive`, global scope, main element.
const DEVICE_IS_ALIVE: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"livn"),
    scope: four_cc(b"glob"),
    element: 0,
};

/// `kAudioObjectPropertyName` (`kAudioDevicePropertyDeviceNameCFString`),
/// global scope, main element — the name `cpal::Device::name()` returns.
const DEVICE_NAME: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
    selector: four_cc(b"lnam"),
    scope: four_cc(b"glob"),
    element: 0,
};

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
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

fn read_device_name(object: AudioObjectId) -> Option<String> {
    let mut cf_ref: CFStringRef = ptr::null();
    let mut size = size_of::<CFStringRef>() as u32;
    // SAFETY: `DEVICE_NAME`, `size` and `cf_ref` outlive the call. On
    // `NO_ERROR`, Core Audio returns a +1 retained `CFStringRef` (or null).
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &DEVICE_NAME,
            0,
            ptr::null(),
            &mut size,
            ptr::from_mut(&mut cf_ref).cast(),
        )
    };
    if status != NO_ERROR || cf_ref.is_null() {
        return None;
    }
    // SAFETY: `cf_ref` is non-null and owned (+1 retained) by us.
    let name = unsafe { CFString::wrap_under_create_rule(cf_ref) }.to_string();
    (!name.is_empty()).then_some(name)
}

fn has_input_streams(device: AudioObjectId) -> bool {
    let mut size: u32 = 0;
    // SAFETY: `INPUT_STREAMS` and `size` outlive the call, which only writes
    // the byte length into `size`.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(device, &INPUT_STREAMS, 0, ptr::null(), &mut size)
    };
    status == NO_ERROR && size > 0
}

fn is_device_alive(device: AudioObjectId) -> bool {
    // If a device does not report liveness, treat it as alive and let cpal decide.
    read_u32(device, &DEVICE_IS_ALIVE).is_none_or(|alive| alive != 0)
}

fn all_devices() -> Vec<AudioObjectId> {
    let mut size: u32 = 0;
    // SAFETY: `HARDWARE_DEVICES` and `size` outlive the call.
    let status = unsafe {
        AudioObjectGetPropertyDataSize(SYSTEM_OBJECT, &HARDWARE_DEVICES, 0, ptr::null(), &mut size)
    };
    if status != NO_ERROR || size == 0 {
        return Vec::new();
    }
    let count = (size as usize) / size_of::<AudioObjectId>();
    let mut devices = vec![UNKNOWN_OBJECT; count];
    // SAFETY: `devices` has capacity for `count * size_of::<AudioObjectId>()`
    // bytes, matching `size`.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &HARDWARE_DEVICES,
            0,
            ptr::null(),
            &mut size,
            devices.as_mut_ptr().cast(),
        )
    };
    if status != NO_ERROR {
        return Vec::new();
    }
    let filled = ((size as usize) / size_of::<AudioObjectId>()).min(devices.len());
    devices.truncate(filled);
    devices.retain(|&id| id != UNKNOWN_OBJECT);
    devices
}

pub(super) fn default_input_if_bluetooth() -> Option<BluetoothDefault> {
    let device = read_u32(SYSTEM_OBJECT, &DEFAULT_INPUT_DEVICE)?;
    if device == UNKNOWN_OBJECT {
        return None;
    }
    let transport = read_u32(device, &TRANSPORT_TYPE)?;
    if classify_coreaudio_transport(transport) != InputTransport::Bluetooth {
        return None;
    }
    Some(BluetoothDefault {
        name: read_device_name(device),
    })
}

pub(super) fn list_input_candidates() -> Vec<InputCandidate> {
    all_devices()
        .into_iter()
        .filter(|&device| has_input_streams(device) && is_device_alive(device))
        .filter_map(|device| {
            let transport = classify_coreaudio_transport(read_u32(device, &TRANSPORT_TYPE)?);
            let name = read_device_name(device)?;
            Some(InputCandidate { name, transport })
        })
        .collect()
}
