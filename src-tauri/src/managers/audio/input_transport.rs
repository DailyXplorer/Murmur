//! Classifies microphone transports so dictation can avoid opening a Bluetooth
//! headset's microphone (which switches the headset to its low-quality call
//! profile and drops music to mono) when the microphone setting is "Default".

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InputTransport {
    BuiltIn,
    Wired,
    Bluetooth,
    Other,
}

impl InputTransport {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::BuiltIn => "built-in",
            Self::Wired => "wired",
            Self::Bluetooth => "Bluetooth",
            Self::Other => "other",
        }
    }
}

/// An input device reported by the OS with its cpal-matching display name and
/// transport kind. Never log `name`: it often holds the owner's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct InputCandidate {
    pub(super) name: String,
    pub(super) transport: InputTransport,
}

/// Information about the current system default input when it is a Bluetooth
/// device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BluetoothDefault {
    /// Display name of the Bluetooth default device when readable, used to
    /// notice later if the system default switches to another microphone.
    pub(super) name: Option<String>,
}

const fn four_cc(code: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*code)
}

const BUILT_IN: u32 = four_cc(b"bltn");
const BLUETOOTH: u32 = four_cc(b"blue");
const BLUETOOTH_LE: u32 = four_cc(b"blea");
const USB: u32 = four_cc(b"usb ");
const THUNDERBOLT: u32 = four_cc(b"thun");
const FIREWIRE: u32 = four_cc(b"1394");
const PCI: u32 = four_cc(b"pci ");
const HDMI: u32 = four_cc(b"hdmi");
const DISPLAY_PORT: u32 = four_cc(b"dprt");
const AVB: u32 = four_cc(b"eavb");
const CONTINUITY_WIRED: u32 = four_cc(b"ccwd");

/// Maps a Core Audio `kAudioDevicePropertyTransportType` value to our
/// transport categories. Virtual, aggregate, AirPlay, wireless Continuity
/// Camera, and unknown devices are `Other` and are never chosen as a fallback.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(super) fn classify_coreaudio_transport(transport: u32) -> InputTransport {
    match transport {
        BLUETOOTH | BLUETOOTH_LE => InputTransport::Bluetooth,
        BUILT_IN => InputTransport::BuiltIn,
        USB | THUNDERBOLT | FIREWIRE | PCI | HDMI | DISPLAY_PORT | AVB | CONTINUITY_WIRED => {
            InputTransport::Wired
        }
        _ => InputTransport::Other,
    }
}

/// Maps a Windows `PKEY_Device_EnumeratorName` bus string to our transport
/// categories. Virtual/software drivers (`ROOT`, `SWD`, etc.) become `Other`
/// and are never chosen as a fallback.
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(super) fn classify_windows_enumerator(enumerator: &str) -> InputTransport {
    let bus = enumerator.trim().to_ascii_uppercase();
    if bus.is_empty() {
        return InputTransport::Other;
    }
    if bus.starts_with("BTH") {
        return InputTransport::Bluetooth;
    }
    if bus == "USB" || bus.starts_with("USB") || bus == "1394" || bus == "THUNDERBOLT" {
        return InputTransport::Wired;
    }
    if matches!(
        bus.as_str(),
        "HDAUDIO" | "INTELAUDIO" | "SOUNDWIRE" | "ACPI" | "PCI" | "ACP"
    ) || (bus.contains("AUDIO") && !bus.contains("VIRTUAL"))
    {
        return InputTransport::BuiltIn;
    }
    InputTransport::Other
}

/// Picks the preferred non-Bluetooth fallback from `candidates` that is also
/// present in `available_names` (from cpal). Prefers `BuiltIn` over `Wired`;
/// ignores `Bluetooth` and `Other`.
pub(super) fn pick_fallback_input<'a>(
    candidates: &'a [InputCandidate],
    available_names: &[&str],
) -> Option<&'a InputCandidate> {
    let usable = |transport| {
        candidates
            .iter()
            .find(|c| c.transport == transport && available_names.contains(&c.name.as_str()))
    };
    usable(InputTransport::BuiltIn).or_else(|| usable(InputTransport::Wired))
}

/// Returns `Some` only when the current system default input is a Bluetooth
/// device. Fast path: does not enumerate all devices.
pub(super) fn default_input_if_bluetooth() -> Option<BluetoothDefault> {
    #[cfg(target_os = "macos")]
    {
        macos::default_input_if_bluetooth()
    }
    #[cfg(target_os = "windows")]
    {
        windows::default_input_if_bluetooth()
    }
}

/// Lists all active OS input devices with their display names and transports.
pub(super) fn list_input_candidates() -> Vec<InputCandidate> {
    #[cfg(target_os = "macos")]
    {
        macos::list_input_candidates()
    }
    #[cfg(target_os = "windows")]
    {
        windows::list_input_candidates()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(name: &str, transport: InputTransport) -> InputCandidate {
        InputCandidate {
            name: name.to_string(),
            transport,
        }
    }

    #[test]
    fn coreaudio_transports_are_classified_cleanly() {
        use InputTransport::*;
        for (code, expected) in [
            (b"blue", Bluetooth),
            (b"blea", Bluetooth),
            (b"bltn", BuiltIn),
            (b"usb ", Wired),
            (b"thun", Wired),
            (b"1394", Wired),
            (b"pci ", Wired),
            (b"hdmi", Wired),
            (b"dprt", Wired),
            (b"eavb", Wired),
            (b"ccwd", Wired),
            (b"virt", Other),
            (b"grup", Other),
            (b"airp", Other),
            (b"ccwl", Other),
            (b"\0\0\0\0", Other),
        ] {
            assert_eq!(
                classify_coreaudio_transport(four_cc(code)),
                expected,
                "{code:?}"
            );
        }
    }

    #[test]
    fn windows_enumerators_are_classified_cleanly() {
        use InputTransport::*;
        for (bus, expected) in [
            ("BTHENUM", Bluetooth),
            ("BTHHFENUM", Bluetooth),
            ("bthle", Bluetooth),
            ("HDAUDIO", BuiltIn),
            ("INTELAUDIO", BuiltIn),
            ("SoundWire", BuiltIn),
            ("ACPI", BuiltIn),
            ("PCI", BuiltIn),
            ("ACP", BuiltIn),
            ("USB", Wired),
            ("USBSTOR", Wired),
            ("1394", Wired),
            ("THUNDERBOLT", Wired),
            ("ROOT", Other),
            ("SWD", Other),
            ("VIRTUALAUDIO", Other),
            ("", Other),
        ] {
            assert_eq!(classify_windows_enumerator(bus), expected, "{bus:?}");
        }
    }

    #[test]
    fn prefers_builtin_over_wired_and_ignores_bluetooth_and_virtual() {
        let candidates = vec![
            candidate("AirPods Pro", InputTransport::Bluetooth),
            candidate("BlackHole 2ch", InputTransport::Other),
            candidate("USB Desk Mic", InputTransport::Wired),
            candidate("MacBook Pro Microphone", InputTransport::BuiltIn),
        ];
        let available = [
            "AirPods Pro",
            "BlackHole 2ch",
            "USB Desk Mic",
            "MacBook Pro Microphone",
        ];

        let picked = pick_fallback_input(&candidates, &available).unwrap();
        assert_eq!(picked.name, "MacBook Pro Microphone");
        assert_eq!(picked.transport, InputTransport::BuiltIn);
    }

    #[test]
    fn falls_back_to_wired_when_no_builtin_exists() {
        let candidates = vec![
            candidate("AirPods Pro", InputTransport::Bluetooth),
            candidate("Virtual Mic", InputTransport::Other),
            candidate("USB Desk Mic", InputTransport::Wired),
        ];
        let available = ["AirPods Pro", "Virtual Mic", "USB Desk Mic"];

        let picked = pick_fallback_input(&candidates, &available).unwrap();
        assert_eq!(picked.name, "USB Desk Mic");
        assert_eq!(picked.transport, InputTransport::Wired);
    }

    #[test]
    fn skips_candidates_absent_from_cpal_devices() {
        let candidates = vec![
            candidate("Hidden Built-in", InputTransport::BuiltIn),
            candidate("USB Desk Mic", InputTransport::Wired),
        ];
        let available = ["AirPods Pro", "USB Desk Mic"];

        let picked = pick_fallback_input(&candidates, &available).unwrap();
        assert_eq!(picked.name, "USB Desk Mic");
    }

    #[test]
    fn returns_none_when_only_bluetooth_or_virtual_inputs_exist() {
        let candidates = vec![
            candidate("AirPods Pro", InputTransport::Bluetooth),
            candidate("BlackHole 2ch", InputTransport::Other),
        ];
        let available = ["AirPods Pro", "BlackHole 2ch"];

        assert!(pick_fallback_input(&candidates, &available).is_none());
    }
}
