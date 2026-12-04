//! Windows global mouse hook (`WH_MOUSE_LL`, listen-only).
//!
//! Watches middle click (`WM_MBUTTONDOWN`/`UP`) and side buttons
//! (`WM_XBUTTONDOWN`/`UP` for `XBUTTON1`/`XBUTTON2`). Every mouse event is
//! passed straight to `CallNextHookEx` so default button actions in other apps
//! remain untouched.

use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::JoinHandle;

use log::{error, info};
use tauri::AppHandle;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    WH_MOUSE_LL, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_QUIT, WM_USER, WM_XBUTTONDOWN, WM_XBUTTONUP,
    XBUTTON1, XBUTTON2,
};

use super::mouse::{Binding, HookDispatch, MouseButton, ALT, CONTROL, SHIFT, SUPER};

pub(super) struct PlatformHook {
    thread_id: u32,
    hook_thread: JoinHandle<()>,
}

impl PlatformHook {
    pub(super) fn stop(self) {
        // SAFETY: `thread_id` is the hook thread's id, whose message queue was
        // created before `start` returned.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        let _ = self.hook_thread.join();
        info!("Stopped watching mouse buttons for shortcuts");
    }
}

thread_local! {
    static STATE: RefCell<Option<HookDispatch>> = const { RefCell::new(None) };
}

fn decode_message(message: u32, mouse_data: u32) -> Option<(MouseButton, bool)> {
    let xbutton = ((mouse_data >> 16) & 0xffff) as u16;
    match message {
        WM_MBUTTONDOWN => Some((MouseButton::Middle, true)),
        WM_MBUTTONUP => Some((MouseButton::Middle, false)),
        WM_XBUTTONDOWN if xbutton == XBUTTON1 => Some((MouseButton::Button4, true)),
        WM_XBUTTONDOWN if xbutton == XBUTTON2 => Some((MouseButton::Button5, true)),
        WM_XBUTTONUP if xbutton == XBUTTON1 => Some((MouseButton::Button4, false)),
        WM_XBUTTONUP if xbutton == XBUTTON2 => Some((MouseButton::Button5, false)),
        _ => None,
    }
}

fn is_down(virtual_key: i32) -> bool {
    // SAFETY: plain query of the asynchronous key state.
    (unsafe { GetAsyncKeyState(virtual_key) } as u16 & 0x8000) != 0
}

fn current_modifiers() -> u8 {
    let mut mask = 0u8;
    if is_down(i32::from(VK_CONTROL.0)) {
        mask |= CONTROL;
    }
    if is_down(i32::from(VK_SHIFT.0)) {
        mask |= SHIFT;
    }
    if is_down(i32::from(VK_MENU.0)) {
        mask |= ALT;
    }
    if is_down(i32::from(VK_LWIN.0)) || is_down(i32::from(VK_RWIN.0)) {
        mask |= SUPER;
    }
    mask
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `lparam` points to an MSLLHOOKSTRUCT.
        let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if let Some((button, down)) = decode_message(wparam.0 as u32, event.mouseData) {
            let modifiers = if down { current_modifiers() } else { 0 };
            STATE.with(|state| {
                if let Some(dispatch) = state.borrow_mut().as_mut() {
                    dispatch.on_button(button, down, modifiers);
                }
            });
        }
    }
    // SAFETY: passes the event on unchanged; the hook never swallows clicks.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Starts the low-level mouse hook thread and a dispatcher thread so the hook
/// callback never blocks.
pub(super) fn start(app: AppHandle) -> Result<PlatformHook, String> {
    let (events, received) = mpsc::channel::<(Binding, bool)>();
    std::thread::Builder::new()
        .name("mouse-shortcuts".into())
        .spawn(move || {
            for ((id, text), pressed) in received {
                crate::shortcut::handler::handle_shortcut_event(&app, &id, &text, pressed);
            }
        })
        .map_err(|e| format!("Couldn't start the mouse shortcut dispatcher: {e}"))?;

    let (ready, installed) = mpsc::channel::<Result<u32, String>>();
    let hook_thread = std::thread::Builder::new()
        .name("mouse-hook".into())
        .spawn(move || {
            // SAFETY: installs a low-level mouse hook for this thread's
            // lifetime, pumps its message loop, and removes the hook on exit.
            unsafe {
                let module = match GetModuleHandleW(PCWSTR::null()) {
                    Ok(module) => HINSTANCE(module.0),
                    Err(e) => {
                        let _ = ready.send(Err(format!("GetModuleHandle failed: {e}")));
                        return;
                    }
                };
                let hook = match SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), Some(module), 0) {
                    Ok(hook) => hook,
                    Err(e) => {
                        let _ = ready.send(Err(format!("Couldn't watch mouse buttons: {e}")));
                        return;
                    }
                };
                STATE.with(|state| {
                    *state.borrow_mut() = Some(HookDispatch::new(events));
                });

                // Force message-queue creation before signalling `ready` so a
                // prompt `PostThreadMessageW(..., WM_QUIT, ...)` cannot race.
                let mut message = MSG::default();
                let _ = PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE);

                let _ = ready.send(Ok(GetCurrentThreadId()));

                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    DispatchMessageW(&message);
                }

                let _ = UnhookWindowsHookEx(hook);
                STATE.with(|state| {
                    if let Some(mut dispatch) = state.borrow_mut().take() {
                        dispatch.drain_pressed();
                    }
                });
            }
        })
        .map_err(|e| format!("Couldn't start the mouse hook thread: {e}"))?;

    match installed.recv() {
        Ok(Ok(thread_id)) => {
            info!("Watching mouse buttons for shortcuts");
            Ok(PlatformHook {
                thread_id,
                hook_thread,
            })
        }
        Ok(Err(error)) => {
            let _ = hook_thread.join();
            error!("{error}");
            Err(error)
        }
        Err(_) => {
            let _ = hook_thread.join();
            let error = "The mouse hook thread stopped".to_string();
            error!("{error}");
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
    };

    fn xdata(button: u16) -> u32 {
        u32::from(button) << 16
    }

    #[test]
    fn decodes_middle_and_xbuttons_and_ignores_left_right_and_move() {
        assert_eq!(
            decode_message(WM_MBUTTONDOWN, 0),
            Some((MouseButton::Middle, true))
        );
        assert_eq!(
            decode_message(WM_MBUTTONUP, 0),
            Some((MouseButton::Middle, false))
        );
        assert_eq!(
            decode_message(WM_XBUTTONDOWN, xdata(XBUTTON1)),
            Some((MouseButton::Button4, true))
        );
        assert_eq!(
            decode_message(WM_XBUTTONUP, xdata(XBUTTON1)),
            Some((MouseButton::Button4, false))
        );
        assert_eq!(
            decode_message(WM_XBUTTONDOWN, xdata(XBUTTON2)),
            Some((MouseButton::Button5, true))
        );
        assert_eq!(
            decode_message(WM_XBUTTONUP, xdata(XBUTTON2)),
            Some((MouseButton::Button5, false))
        );

        assert_eq!(decode_message(WM_LBUTTONDOWN, 0), None);
        assert_eq!(decode_message(WM_LBUTTONUP, 0), None);
        assert_eq!(decode_message(WM_RBUTTONDOWN, 0), None);
        assert_eq!(decode_message(WM_RBUTTONUP, 0), None);
        assert_eq!(decode_message(WM_MOUSEMOVE, 0), None);
        assert_eq!(decode_message(WM_XBUTTONDOWN, xdata(3)), None);
    }
}
