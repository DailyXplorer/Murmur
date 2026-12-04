//! Global mouse-button shortcuts (middle click and side buttons).
//!
//! `tauri-plugin-global-shortcut` handles keyboard keys only, so shortcuts
//! bound to mouse buttons are watched by a listen-only OS hook: `CGEventTap`
//! on macOS (`mouse_macos.rs`) and `WH_MOUSE_LL` on Windows
//! (`mouse_windows.rs`). The hook starts only when a mouse binding is
//! registered and stops as soon as the last mouse binding is unregistered.

use std::sync::mpsc::Sender;
use std::sync::{Mutex, MutexGuard};

use tauri::AppHandle;

#[cfg(target_os = "macos")]
use super::mouse_macos as platform;
#[cfg(target_os = "windows")]
use super::mouse_windows as platform;

pub(super) const CONTROL: u8 = 1;
pub(super) const SHIFT: u8 = 2;
pub(super) const ALT: u8 = 4;
pub(super) const SUPER: u8 = 8;

/// A recordable mouse button. Left and right clicks are excluded so the UI
/// stays usable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Middle button (scroll-wheel click).
    Middle,
    /// Side button 1 (Back / XButton1).
    Button4,
    /// Side button 2 (Forward / XButton2).
    Button5,
}

impl MouseButton {
    /// Parses a binding token for a mouse button. Left and right clicks are
    /// never accepted.
    pub fn parse_token(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mouse3" => Some(Self::Middle),
            "mouse4" => Some(Self::Button4),
            "mouse5" => Some(Self::Button5),
            _ => None,
        }
    }

    /// Maps macOS `kCGMouseEventButtonNumber` / `NSEvent.buttonNumber` to a
    /// supported mouse button. Buttons 0 (left) and 1 (right) are ignored.
    #[cfg(any(target_os = "macos", test))]
    pub(super) fn from_macos_button(number: i64) -> Option<Self> {
        match number {
            2 => Some(Self::Middle),
            3 => Some(Self::Button4),
            4 => Some(Self::Button5),
            _ => None,
        }
    }

    /// Canonical token stored in settings (`"mouse3"`, `"mouse4"`, `"mouse5"`).
    #[cfg(any(target_os = "macos", test))]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Middle => "mouse3",
            Self::Button4 => "mouse4",
            Self::Button5 => "mouse5",
        }
    }

    /// English fallback name for notifications when no frontend i18n runs.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Middle => "Middle click",
            Self::Button4 => "Mouse 4",
            Self::Button5 => "Mouse 5",
        }
    }
}

/// A mouse button, optionally combined with keyboard modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MouseShortcut {
    pub modifiers: u8,
    pub button: MouseButton,
}

impl MouseShortcut {
    /// Parses a mouse shortcut such as `"mouse4"`, `"ctrl+mouse5"`, or
    /// `"option+shift+mouse3"`, in any part order or modifier spelling.
    /// Rejects left/right clicks, duplicate modifiers, multiple buttons, or
    /// keyboard main keys.
    pub fn parse(raw: &str) -> Option<Self> {
        let mut modifiers = 0u8;
        let mut button: Option<MouseButton> = None;

        for part in raw.split('+') {
            let token = part.trim().to_ascii_lowercase();
            if token.is_empty() {
                return None;
            }
            if let Some(parsed_button) = MouseButton::parse_token(&token) {
                if button.is_some() {
                    return None;
                }
                button = Some(parsed_button);
                continue;
            }
            let modifier = match token.as_str() {
                "ctrl" | "control" => CONTROL,
                "shift" => SHIFT,
                "alt" | "option" => ALT,
                "super" | "win" | "windows" | "meta" | "command" | "cmd" => SUPER,
                _ => return None,
            };
            if modifiers & modifier != 0 {
                return None;
            }
            modifiers |= modifier;
        }

        Some(Self {
            modifiers,
            button: button?,
        })
    }

    /// Formats the shortcut in the canonical token order the frontend recorder
    /// emits (`ctrl`, `option`, `shift`, `command`, then the button).
    #[cfg(any(target_os = "macos", test))]
    pub(super) fn format_binding(self) -> String {
        let mut parts = Vec::with_capacity(5);
        if self.modifiers & CONTROL != 0 {
            parts.push("ctrl");
        }
        if self.modifiers & ALT != 0 {
            parts.push("option");
        }
        if self.modifiers & SHIFT != 0 {
            parts.push("shift");
        }
        if self.modifiers & SUPER != 0 {
            parts.push("command");
        }
        parts.push(self.button.token());
        parts.join("+")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Transition {
    Pressed(MouseShortcut),
    Released(MouseShortcut),
}

/// Tracks which mouse buttons currently hold an active shortcut.
///
/// Releasing a modifier before releasing the mouse button still ends the
/// active shortcut when the mouse button goes up, so hold-to-talk with a
/// modifier (e.g. `Ctrl + Mouse 4`) never gets stuck.
#[derive(Default)]
pub(super) struct MouseTracker {
    active: Vec<(MouseButton, MouseShortcut)>,
}

impl MouseTracker {
    pub(super) fn button_down(
        &mut self,
        button: MouseButton,
        modifiers: u8,
        shortcuts: &[MouseShortcut],
    ) -> Option<Transition> {
        if self.active.iter().any(|(b, _)| *b == button) {
            return None;
        }
        let shortcut = *shortcuts
            .iter()
            .find(|shortcut| shortcut.button == button && shortcut.modifiers == modifiers)?;
        self.active.push((button, shortcut));
        Some(Transition::Pressed(shortcut))
    }

    pub(super) fn button_up(&mut self, button: MouseButton) -> Option<Transition> {
        let index = self.active.iter().position(|(b, _)| *b == button)?;
        let (_, shortcut) = self.active.remove(index);
        Some(Transition::Released(shortcut))
    }

    pub(super) fn clear(&mut self) {
        self.active.clear();
    }
}

/// A registered mouse shortcut's binding id and its text, as the shortcut
/// handler expects them.
pub(super) type Binding = (String, String);

/// Shared dispatch state used inside the platform hook thread.
pub(super) struct HookDispatch {
    tracker: MouseTracker,
    /// Active bindings by button, kept so a button release reaches the handler
    /// even if the binding was unregistered before the user let go.
    pressed: Vec<(MouseButton, Binding)>,
    events: Sender<(Binding, bool)>,
}

impl HookDispatch {
    pub(super) fn new(events: Sender<(Binding, bool)>) -> Self {
        Self {
            tracker: MouseTracker::default(),
            pressed: Vec::new(),
            events,
        }
    }

    pub(super) fn on_button(&mut self, button: MouseButton, down: bool, modifiers: u8) {
        if down {
            let registered = registered();
            let shortcuts: Vec<MouseShortcut> =
                registered.iter().map(|(shortcut, _)| *shortcut).collect();
            if let Some(Transition::Pressed(shortcut)) =
                self.tracker.button_down(button, modifiers, &shortcuts)
            {
                if let Some((_, binding)) = registered.iter().find(|(s, _)| *s == shortcut) {
                    self.pressed.push((button, binding.clone()));
                    let _ = self.events.send((binding.clone(), true));
                }
            }
        } else if self.tracker.button_up(button).is_some() {
            if let Some(index) = self.pressed.iter().position(|(b, _)| *b == button) {
                let (_, binding) = self.pressed.remove(index);
                let _ = self.events.send((binding, false));
            }
        }
    }

    /// Emits releases for any buttons still held when the hook stops.
    pub(super) fn drain_pressed(&mut self) {
        self.tracker.clear();
        for (_, binding) in self.pressed.drain(..) {
            let _ = self.events.send((binding, false));
        }
    }
}

/// Lock ordering: `HOOK_LIFECYCLE` is always acquired before `REGISTERED` and
/// is never touched by the hook callback, so stopping the hook thread while
/// holding `HOOK_LIFECYCLE` cannot deadlock.
static HOOK_LIFECYCLE: Mutex<Option<platform::PlatformHook>> = Mutex::new(None);
static REGISTERED: Mutex<Vec<(MouseShortcut, Binding)>> = Mutex::new(Vec::new());

fn registered() -> MutexGuard<'static, Vec<(MouseShortcut, Binding)>> {
    REGISTERED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn hook_lifecycle() -> MutexGuard<'static, Option<platform::PlatformHook>> {
    HOOK_LIFECYCLE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn register_into<H>(
    hook_slot: &mut Option<H>,
    bindings: &Mutex<Vec<(MouseShortcut, Binding)>>,
    id: &str,
    text: &str,
    shortcut: MouseShortcut,
    start_hook: impl FnOnce() -> Result<H, String>,
) -> Result<(), String> {
    {
        let registered = bindings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if registered.iter().any(|(existing, _)| *existing == shortcut) {
            return Err(format!("Shortcut '{text}' is already in use"));
        }
    }
    if hook_slot.is_none() {
        *hook_slot = Some(start_hook()?);
    }
    let mut registered = bindings
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    registered.push((shortcut, (id.to_string(), text.to_string())));
    Ok(())
}

fn unregister_from<H>(
    hook_slot: &mut Option<H>,
    bindings: &Mutex<Vec<(MouseShortcut, Binding)>>,
    shortcut: MouseShortcut,
    stop_hook: impl FnOnce(H),
) -> Result<(), String> {
    let empty = {
        let mut registered = bindings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let before = registered.len();
        registered.retain(|(existing, _)| *existing != shortcut);
        if registered.len() == before {
            return Err("Shortcut is not registered".to_string());
        }
        registered.is_empty()
    };
    if empty {
        if let Some(hook) = hook_slot.take() {
            stop_hook(hook);
        }
    }
    Ok(())
}

pub fn is_registered(shortcut: MouseShortcut) -> bool {
    registered()
        .iter()
        .any(|(existing, _)| *existing == shortcut)
}

/// Registers `shortcut` for `id`, starting the OS mouse hook if it is not yet
/// running.
pub fn register(
    app: &AppHandle,
    id: &str,
    text: &str,
    shortcut: MouseShortcut,
) -> Result<(), String> {
    let mut hook_slot = hook_lifecycle();
    register_into(&mut hook_slot, &REGISTERED, id, text, shortcut, || {
        platform::start(app.clone())
    })
}

/// Unregisters `shortcut`, stopping the OS mouse hook once no mouse bindings
/// remain.
pub fn unregister(shortcut: MouseShortcut) -> Result<(), String> {
    let mut hook_slot = hook_lifecycle();
    unregister_from(&mut hook_slot, &REGISTERED, shortcut, |hook| hook.stop())
}

/// Generation token for one macOS local mouse-capture session.
#[cfg(target_os = "macos")]
pub use platform::CaptureToken;

/// Reserves a local mouse-button capture session on macOS before global
/// shortcuts are suspended so a concurrent stop cancels the subsequent install.
#[cfg(target_os = "macos")]
pub fn begin_capture() -> CaptureToken {
    platform::begin_capture()
}

/// Starts local mouse-button capture on macOS while a Settings shortcut field
/// waits for input, because WKWebView does not forward side buttons to the DOM.
#[cfg(target_os = "macos")]
pub fn start_capture(app: &AppHandle, token: CaptureToken) {
    platform::start_capture(app, token);
}

/// Stops local mouse-button capture on macOS.
#[cfg(target_os = "macos")]
pub fn stop_capture(app: &AppHandle) {
    platform::stop_capture(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse4() -> MouseShortcut {
        MouseShortcut::parse("mouse4").unwrap()
    }

    fn ctrl_mouse4() -> MouseShortcut {
        MouseShortcut::parse("ctrl+mouse4").unwrap()
    }

    fn mouse5() -> MouseShortcut {
        MouseShortcut::parse("mouse5").unwrap()
    }

    #[test]
    fn parses_supported_mouse_buttons_and_modifiers_in_any_order() {
        assert_eq!(
            MouseShortcut::parse("mouse3"),
            Some(MouseShortcut {
                modifiers: 0,
                button: MouseButton::Middle,
            })
        );
        assert_eq!(
            MouseShortcut::parse("mouse4"),
            Some(MouseShortcut {
                modifiers: 0,
                button: MouseButton::Button4,
            })
        );
        assert_eq!(
            MouseShortcut::parse("mouse5"),
            Some(MouseShortcut {
                modifiers: 0,
                button: MouseButton::Button5,
            })
        );
        assert_eq!(MouseShortcut::parse("Ctrl + Mouse4"), Some(ctrl_mouse4()));
        assert_eq!(MouseShortcut::parse("mouse4+control"), Some(ctrl_mouse4()));
        assert_eq!(
            MouseShortcut::parse("option+shift+mouse5"),
            MouseShortcut::parse("Shift+Alt+Mouse5")
        );
        assert_eq!(
            MouseShortcut::parse("command+mouse3"),
            MouseShortcut::parse("super+mouse3")
        );
    }

    #[test]
    fn rejects_left_right_clicks_and_invalid_mouse_bindings() {
        for rejected in [
            "",
            "mouse0",
            "mouse1",
            "mouse2",
            "ctrl+mouse1",
            "ctrl+mouse2",
            "mouse6",
            "left",
            "right",
            "mouse4+mouse5",
            "ctrl+ctrl+mouse4",
            "ctrl+a+mouse4",
            "fn+mouse4",
            "ctrl+space",
            "ctrl+super",
            "mouse4+",
            "+mouse4",
        ] {
            assert_eq!(MouseShortcut::parse(rejected), None, "{rejected}");
        }
    }

    #[test]
    fn formats_canonical_binding_strings_that_round_trip() {
        let shortcut = MouseShortcut {
            modifiers: CONTROL | ALT | SHIFT | SUPER,
            button: MouseButton::Button4,
        };
        assert_eq!(
            shortcut.format_binding(),
            "ctrl+option+shift+command+mouse4"
        );
        assert_eq!(
            MouseShortcut::parse(&shortcut.format_binding()),
            Some(shortcut)
        );
        assert_eq!(mouse4().format_binding(), "mouse4");
    }

    #[test]
    fn macos_button_numbers_exclude_left_and_right_clicks() {
        assert_eq!(MouseButton::from_macos_button(0), None);
        assert_eq!(MouseButton::from_macos_button(1), None);
        assert_eq!(MouseButton::from_macos_button(2), Some(MouseButton::Middle));
        assert_eq!(
            MouseButton::from_macos_button(3),
            Some(MouseButton::Button4)
        );
        assert_eq!(
            MouseButton::from_macos_button(4),
            Some(MouseButton::Button5)
        );
        assert_eq!(MouseButton::from_macos_button(5), None);
        assert_eq!(MouseButton::from_macos_button(-1), None);
    }

    #[test]
    fn bare_button_press_and_release_fire_matching_transitions() {
        let mut tracker = MouseTracker::default();
        let shortcuts = [mouse4()];

        assert_eq!(
            tracker.button_down(MouseButton::Button4, 0, &shortcuts),
            Some(Transition::Pressed(mouse4()))
        );
        // Repeated down while held is ignored.
        assert_eq!(
            tracker.button_down(MouseButton::Button4, 0, &shortcuts),
            None
        );
        assert_eq!(
            tracker.button_up(MouseButton::Button4),
            Some(Transition::Released(mouse4()))
        );
        // Stray release while idle is ignored.
        assert_eq!(tracker.button_up(MouseButton::Button4), None);
    }

    #[test]
    fn releasing_modifier_before_mouse_button_still_emits_release() {
        let mut tracker = MouseTracker::default();
        let shortcuts = [ctrl_mouse4()];

        // Pressing without Ctrl does not fire.
        assert_eq!(
            tracker.button_down(MouseButton::Button4, 0, &shortcuts),
            None
        );
        // Pressing with Ctrl fires.
        assert_eq!(
            tracker.button_down(MouseButton::Button4, CONTROL, &shortcuts),
            Some(Transition::Pressed(ctrl_mouse4()))
        );
        // User releases Ctrl before releasing Mouse 4: button_up still releases.
        assert_eq!(
            tracker.button_up(MouseButton::Button4),
            Some(Transition::Released(ctrl_mouse4()))
        );
    }

    #[test]
    fn extra_modifiers_do_not_trigger_bare_mouse_shortcut() {
        let mut tracker = MouseTracker::default();
        let shortcuts = [mouse4()];

        assert_eq!(
            tracker.button_down(MouseButton::Button4, CONTROL, &shortcuts),
            None
        );
        assert_eq!(tracker.button_up(MouseButton::Button4), None);
    }

    #[test]
    fn double_tap_sequence_delivers_press_and_release_for_each_tap() {
        let mut tracker = MouseTracker::default();
        let shortcuts = [mouse4()];

        for _ in 0..2 {
            assert_eq!(
                tracker.button_down(MouseButton::Button4, 0, &shortcuts),
                Some(Transition::Pressed(mouse4()))
            );
            assert_eq!(
                tracker.button_up(MouseButton::Button4),
                Some(Transition::Released(mouse4()))
            );
        }
    }

    #[test]
    fn multiple_mouse_buttons_and_modifier_variants_track_independently() {
        let mut tracker = MouseTracker::default();
        let shortcuts = [mouse4(), ctrl_mouse4(), mouse5()];

        assert_eq!(
            tracker.button_down(MouseButton::Button4, CONTROL, &shortcuts),
            Some(Transition::Pressed(ctrl_mouse4()))
        );
        assert_eq!(
            tracker.button_down(MouseButton::Button5, 0, &shortcuts),
            Some(Transition::Pressed(mouse5()))
        );
        assert_eq!(
            tracker.button_up(MouseButton::Button5),
            Some(Transition::Released(mouse5()))
        );
        assert_eq!(
            tracker.button_up(MouseButton::Button4),
            Some(Transition::Released(ctrl_mouse4()))
        );
    }

    #[test]
    fn hook_starts_on_first_mouse_binding_and_stops_when_last_is_removed() {
        let mut hook_slot: Option<usize> = None;
        let bindings = Mutex::new(Vec::new());
        let mut starts = 0usize;
        let mut stops = 0usize;

        register_into(
            &mut hook_slot,
            &bindings,
            "transcribe",
            "mouse4",
            mouse4(),
            || {
                starts += 1;
                Ok(starts)
            },
        )
        .unwrap();
        assert_eq!(starts, 1);
        assert_eq!(hook_slot, Some(1));

        // Duplicate is refused without restarting the hook.
        assert!(register_into(
            &mut hook_slot,
            &bindings,
            "cancel",
            "mouse4",
            mouse4(),
            || {
                starts += 1;
                Ok(starts)
            },
        )
        .is_err());
        assert_eq!(starts, 1);

        // Second distinct mouse binding reuses the running hook.
        register_into(
            &mut hook_slot,
            &bindings,
            "paste_last",
            "mouse5",
            mouse5(),
            || {
                starts += 1;
                Ok(starts)
            },
        )
        .unwrap();
        assert_eq!(starts, 1);

        // Removing the first binding keeps the hook alive for the second.
        unregister_from(&mut hook_slot, &bindings, mouse4(), |_| stops += 1).unwrap();
        assert_eq!(stops, 0);
        assert_eq!(hook_slot, Some(1));

        // Removing the last binding stops the hook.
        unregister_from(&mut hook_slot, &bindings, mouse5(), |_| stops += 1).unwrap();
        assert_eq!(stops, 1);
        assert_eq!(hook_slot, None);
    }

    #[test]
    fn failed_hook_start_leaves_no_binding_registered() {
        let mut hook_slot: Option<()> = None;
        let bindings = Mutex::new(Vec::new());

        let result = register_into(
            &mut hook_slot,
            &bindings,
            "transcribe",
            "mouse4",
            mouse4(),
            || Err("permission denied".to_string()),
        );
        assert!(result.is_err());
        assert!(hook_slot.is_none());
        assert!(bindings.lock().unwrap().is_empty());
    }
}
