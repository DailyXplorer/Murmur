//! Keyboard input on Windows. `SendInput` cannot address a process: it goes
//! to whichever window has the keyboard focus. Each chord is therefore sent
//! only while the foreground window still belongs to the target process,
//! checked right before injection, on top of the caller's own revalidation.

use super::TargetedModifier;
use crate::voice_commands::VoiceCommand;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC,
    VIRTUAL_KEY, VK_A, VK_CONTROL, VK_END, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT,
    VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR, VK_R, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_TAB,
    VK_V,
};

/// One keystroke to synthesize.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stroke {
    Key(VIRTUAL_KEY),
    /// A UTF-16 code unit typed through `KEYEVENTF_UNICODE`.
    Unit(u16),
}

fn is_extended_key(key: VIRTUAL_KEY) -> bool {
    matches!(
        key,
        VK_PRIOR | VK_NEXT | VK_END | VK_HOME | VK_LEFT | VK_RIGHT
    )
}

fn keyboard_input(stroke: Stroke, key_up: bool) -> INPUT {
    let (virtual_key, scan, mut flags) = match stroke {
        // SAFETY: plain lookup in the active keyboard layout.
        Stroke::Key(key) => {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            if is_extended_key(key) {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            (
                key,
                unsafe { MapVirtualKeyW(u32::from(key.0), MAPVK_VK_TO_VSC) } as u16,
                flags,
            )
        }
        Stroke::Unit(unit) => (VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE),
    };
    if key_up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: virtual_key,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    // SAFETY: `inputs` is a live slice of initialized keyboard INPUTs.
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(format!(
            "Windows accepted {sent} of {} keyboard events",
            inputs.len()
        ))
    }
}

fn require_foreground(pid: i32) -> Result<(), String> {
    let foreground = crate::foreground::window().map(|window| window.pid as i32);
    if foreground == Some(pid) {
        Ok(())
    } else {
        Err("the target app is no longer in front".to_string())
    }
}

/// Windows has no Command key; Control is its shortcut modifier.
fn modifier_key(modifier: TargetedModifier) -> VIRTUAL_KEY {
    match modifier {
        TargetedModifier::Command | TargetedModifier::Control => VK_CONTROL,
    }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: plain query of the asynchronous key state.
    (unsafe { GetAsyncKeyState(i32::from(key.0)) } as u16 & 0x8000) != 0
}

/// Presses Ctrl+V without releasing Control. The caller schedules
/// `release_paste_modifier_to_pid` after the hardware-compatibility hold.
pub fn send_paste_to_pid(pid: i32) -> Result<(), String> {
    // With a Windows key still held, Ctrl+V would become the shell's
    // Win+Ctrl+V. The transcript then stays on the clipboard instead.
    if is_down(VK_LWIN) || is_down(VK_RWIN) {
        return Err("a Windows key is still held".to_string());
    }
    require_foreground(pid)?;
    send(&[
        keyboard_input(Stroke::Key(VK_CONTROL), false),
        keyboard_input(Stroke::Key(VK_V), false),
        keyboard_input(Stroke::Key(VK_V), true),
    ])
}

/// Releases the Control key of a paste chord. Keyboard state is global on
/// Windows, so the release goes out whatever window is now in front: a focus
/// change must not leave Control logically held.
pub fn release_paste_modifier_to_pid(_pid: i32) -> Result<(), String> {
    send(&[keyboard_input(Stroke::Key(VK_CONTROL), true)])
}

/// Sends Return, optionally with a modifier, to the target app.
pub fn send_return_to_pid(pid: i32, modifier: Option<TargetedModifier>) -> Result<(), String> {
    require_foreground(pid)?;
    let modifier = modifier.map(modifier_key);
    let mut inputs = Vec::with_capacity(4);
    inputs.extend(modifier.map(|key| keyboard_input(Stroke::Key(key), false)));
    inputs.push(keyboard_input(Stroke::Key(VK_RETURN), false));
    inputs.push(keyboard_input(Stroke::Key(VK_RETURN), true));
    inputs.extend(modifier.map(|key| keyboard_input(Stroke::Key(key), true)));
    send(&inputs)
}

fn voice_command_shortcut(command: VoiceCommand) -> (&'static [VIRTUAL_KEY], VIRTUAL_KEY) {
    match command {
        VoiceCommand::ScrollDown => (&[], VK_NEXT),
        VoiceCommand::ScrollUp => (&[], VK_PRIOR),
        VoiceCommand::ScrollToTop => (&[VK_CONTROL], VK_HOME),
        VoiceCommand::ScrollToBottom => (&[VK_CONTROL], VK_END),
        VoiceCommand::GoBack => (&[VK_MENU], VK_LEFT),
        VoiceCommand::GoForward => (&[VK_MENU], VK_RIGHT),
        VoiceCommand::ReloadPage => (&[VK_CONTROL], VK_R),
        VoiceCommand::NextTab => (&[VK_CONTROL], VK_TAB),
        VoiceCommand::PreviousTab => (&[VK_CONTROL, VK_SHIFT], VK_TAB),
        VoiceCommand::SelectAll => (&[VK_CONTROL], VK_A),
        VoiceCommand::ZoomIn => (&[VK_CONTROL], VK_OEM_PLUS),
        VoiceCommand::ZoomOut => (&[VK_CONTROL], VK_OEM_MINUS),
    }
}

fn voice_command_inputs(command: VoiceCommand) -> Vec<INPUT> {
    let (modifiers, key) = voice_command_shortcut(command);
    let mut inputs = Vec::with_capacity(2 + modifiers.len() * 2);
    for &modifier in modifiers {
        inputs.push(keyboard_input(Stroke::Key(modifier), false));
    }
    inputs.push(keyboard_input(Stroke::Key(key), false));
    inputs.push(keyboard_input(Stroke::Key(key), true));
    for &modifier in modifiers.iter().rev() {
        inputs.push(keyboard_input(Stroke::Key(modifier), true));
    }
    inputs
}

/// Sends a voice command's shortcut directly to the foreground target process.
pub fn send_voice_command_to_pid(pid: i32, command: VoiceCommand) -> Result<(), String> {
    let (modifiers, _) = voice_command_shortcut(command);
    if !modifiers.is_empty() && (is_down(VK_LWIN) || is_down(VK_RWIN)) {
        return Err("a Windows key is still held".to_string());
    }
    require_foreground(pid)?;
    send(&voice_command_inputs(command))
}

/// The keystrokes that type `text`: line breaks as Return, which apps treat
/// as a new line where a typed control character is ignored, and everything
/// else as UTF-16 units.
fn text_strokes(text: &str) -> Vec<Stroke> {
    text.replace("\r\n", "\n")
        .chars()
        .flat_map(|character| match character {
            '\n' | '\r' => vec![Stroke::Key(VK_RETURN)],
            other => {
                let mut units = [0u16; 2];
                other
                    .encode_utf16(&mut units)
                    .iter()
                    .map(|unit| Stroke::Unit(*unit))
                    .collect()
            }
        })
        .collect()
}

/// Types `text` into the target app, in one `SendInput` call so no other
/// input can interleave with it.
pub fn send_text_to_pid(pid: i32, text: &str) -> Result<(), String> {
    require_foreground(pid)?;
    let inputs: Vec<INPUT> = text_strokes(text)
        .into_iter()
        .flat_map(|stroke| [keyboard_input(stroke, false), keyboard_input(stroke, true)])
        .collect();
    send(&inputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_typed_as_utf16_units_with_line_breaks_as_return() {
        assert_eq!(
            text_strokes("é\r\n😀\nx"),
            vec![
                Stroke::Unit(0xE9),
                Stroke::Key(VK_RETURN),
                Stroke::Unit(0xD83D),
                Stroke::Unit(0xDE00),
                Stroke::Key(VK_RETURN),
                Stroke::Unit(u16::from(b'x')),
            ]
        );
    }

    #[test]
    fn every_shortcut_modifier_is_control_on_windows() {
        assert_eq!(modifier_key(TargetedModifier::Command), VK_CONTROL);
        assert_eq!(modifier_key(TargetedModifier::Control), VK_CONTROL);
    }

    #[test]
    fn a_unicode_unit_carries_no_virtual_key() {
        let input = keyboard_input(Stroke::Unit(0x263A), true);
        // SAFETY: keyboard_input always fills the `ki` member.
        let key = unsafe { input.Anonymous.ki };
        assert_eq!(key.wVk, VIRTUAL_KEY(0));
        assert_eq!(key.wScan, 0x263A);
        assert_eq!(key.dwFlags, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
    }

    #[test]
    fn scroll_down_sets_extended_key_flag_on_page_down() {
        let inputs = voice_command_inputs(VoiceCommand::ScrollDown);
        assert_eq!(inputs.len(), 2);
        // SAFETY: voice_command_inputs builds keyboard INPUTs only.
        let down = unsafe { inputs[0].Anonymous.ki };
        let up = unsafe { inputs[1].Anonymous.ki };
        assert_eq!(down.wVk, VK_NEXT);
        assert_eq!(down.dwFlags, KEYEVENTF_EXTENDEDKEY);
        assert_eq!(up.wVk, VK_NEXT);
        assert_eq!(up.dwFlags, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
    }

    #[test]
    fn previous_tab_releases_modifiers_in_reverse_order() {
        let inputs = voice_command_inputs(VoiceCommand::PreviousTab);
        let keys: Vec<(VIRTUAL_KEY, bool)> = inputs
            .into_iter()
            .map(|input| {
                // SAFETY: voice_command_inputs builds keyboard INPUTs only.
                let ki = unsafe { input.Anonymous.ki };
                (ki.wVk, ki.dwFlags.contains(KEYEVENTF_KEYUP))
            })
            .collect();
        assert_eq!(
            keys,
            vec![
                (VK_CONTROL, false),
                (VK_SHIFT, false),
                (VK_TAB, false),
                (VK_TAB, true),
                (VK_SHIFT, true),
                (VK_CONTROL, true),
            ]
        );
    }
}
