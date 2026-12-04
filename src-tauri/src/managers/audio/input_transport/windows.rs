//! WASAPI endpoint queries for Windows input device transport types. Reads the
//! endpoint property store only; opens no audio stream.

use windows::core::GUID;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

use super::{classify_windows_enumerator, BluetoothDefault, InputCandidate, InputTransport};

/// `PKEY_Device_FriendlyName`: the name `cpal::Device::name()` returns.
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

/// `PKEY_Device_EnumeratorName`: the bus that enumerated the endpoint.
const ENUMERATOR_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 24,
};

struct Com {
    owned: bool,
}

impl Com {
    fn enter() -> Self {
        // SAFETY: plain COM initialization of the calling thread.
        let owned = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        Self { owned }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: balances the successful `CoInitializeEx` in `enter`.
            unsafe { CoUninitialize() };
        }
    }
}

fn enumerator() -> Option<IMMDeviceEnumerator> {
    // SAFETY: COM is initialized on this thread by the caller.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok()
}

fn property_string(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: the variant is read by its tag and cleared once.
    unsafe {
        let mut value = store.GetValue(key).ok()?;
        let inner = &*value.Anonymous.Anonymous;
        let text = if inner.vt == VT_LPWSTR {
            inner.Anonymous.pwszVal.to_string().ok()
        } else {
            None
        };
        let _ = PropVariantClear(&mut value);
        text
    }
}

fn read_device_info(device: &IMMDevice) -> Option<(Option<String>, InputTransport)> {
    // SAFETY: plain call on a live COM interface.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok()?;
    let bus = property_string(&store, &ENUMERATOR_NAME)?;
    let name = property_string(&store, &FRIENDLY_NAME).filter(|s| !s.is_empty());
    Some((name, classify_windows_enumerator(&bus)))
}

pub(super) fn default_input_if_bluetooth() -> Option<BluetoothDefault> {
    let _com = Com::enter();
    let devices = enumerator()?;
    // SAFETY: matches `cpal`'s `default_input_device` (`eCapture`, `eConsole`).
    let default = unsafe { devices.GetDefaultAudioEndpoint(eCapture, eConsole) }.ok()?;
    let (name, transport) = read_device_info(&default)?;
    (transport == InputTransport::Bluetooth).then_some(BluetoothDefault { name })
}

pub(super) fn list_input_candidates() -> Vec<InputCandidate> {
    let _com = Com::enter();
    let Some(enumerator) = enumerator() else {
        return Vec::new();
    };
    // SAFETY: plain calls on live COM interfaces.
    let Ok(devices) = (unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) })
    else {
        return Vec::new();
    };
    let count = unsafe { devices.GetCount() }.unwrap_or(0);
    let mut candidates = Vec::new();
    for index in 0..count {
        let Ok(device) = (unsafe { devices.Item(index) }) else {
            continue;
        };
        if let Some((Some(name), transport)) = read_device_info(&device) {
            candidates.push(InputCandidate { name, transport });
        }
    }
    candidates
}
