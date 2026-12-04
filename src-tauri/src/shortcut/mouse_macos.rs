//! macOS global mouse hook (`CGEventTap`, listen-only) and local capture
//! monitor for Settings shortcut recording.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;

use block2::RcBlock;
use core_foundation::base::{kCFAllocatorDefault, Boolean, TCFType};
use core_foundation::mach_port::CFMachPortRef;
use core_foundation::runloop::{
    kCFRunLoopBeforeWaiting, kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFRunLoop,
    CFRunLoopActivity, CFRunLoopObserver, CFRunLoopObserverContext, CFRunLoopObserverCreate,
    CFRunLoopObserverRef,
};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField,
};
use log::{error, info, warn};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
use tauri::{AppHandle, Emitter};

use super::mouse::{Binding, HookDispatch, MouseButton, MouseShortcut, ALT, CONTROL, SHIFT, SUPER};

pub(super) const MOUSE_SHORTCUT_CAPTURED_EVENT: &str = "mouse-shortcut-captured";

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
}

pub(super) struct PlatformHook {
    run_loop: CFRunLoop,
    hook_thread: JoinHandle<()>,
}

impl PlatformHook {
    pub(super) fn stop(self) {
        self.run_loop.stop();
        let _ = self.hook_thread.join();
        info!("Stopped watching mouse buttons for shortcuts");
    }
}

fn cg_modifiers(flags: CGEventFlags) -> u8 {
    let mut mask = 0u8;
    if flags.contains(CGEventFlags::CGEventFlagControl) {
        mask |= CONTROL;
    }
    if flags.contains(CGEventFlags::CGEventFlagShift) {
        mask |= SHIFT;
    }
    if flags.contains(CGEventFlags::CGEventFlagAlternate) {
        mask |= ALT;
    }
    if flags.contains(CGEventFlags::CGEventFlagCommand) {
        mask |= SUPER;
    }
    mask
}

fn ns_modifiers(flags: NSEventModifierFlags) -> u8 {
    let mut mask = 0u8;
    if flags.contains(NSEventModifierFlags::Control) {
        mask |= CONTROL;
    }
    if flags.contains(NSEventModifierFlags::Shift) {
        mask |= SHIFT;
    }
    if flags.contains(NSEventModifierFlags::Option) {
        mask |= ALT;
    }
    if flags.contains(NSEventModifierFlags::Command) {
        mask |= SUPER;
    }
    mask
}

extern "C" fn on_run_loop_ready(
    _: CFRunLoopObserverRef,
    _: CFRunLoopActivity,
    context: *mut c_void,
) {
    // SAFETY: `context` points to the `mpsc::Sender` on the hook thread's
    // stack, which outlives `CFRunLoop::run_current()`.
    let ready = unsafe { &*(context as *const mpsc::Sender<Result<CFRunLoop, String>>) };
    let _ = ready.send(Ok(CFRunLoop::get_current()));
}

/// Starts the listen-only `CGEventTap` thread and a dispatcher thread so the
/// tap callback never blocks.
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

    let (ready, installed) = mpsc::channel::<Result<CFRunLoop, String>>();
    let hook_thread = std::thread::Builder::new()
        .name("mouse-hook".into())
        .spawn(move || {
            let dispatch = Arc::new(Mutex::new(HookDispatch::new(events)));
            let tap_port = Arc::new(AtomicPtr::<c_void>::new(std::ptr::null_mut()));

            let dispatch_cb = Arc::clone(&dispatch);
            let tap_port_cb = Arc::clone(&tap_port);

            let tap = match CGEventTap::new(
                CGEventTapLocation::Session,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::ListenOnly,
                vec![CGEventType::OtherMouseDown, CGEventType::OtherMouseUp],
                move |_proxy, event_type, event| {
                    match event_type {
                        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                            let port = tap_port_cb.load(Ordering::Acquire);
                            if !port.is_null() {
                                // SAFETY: `port` is the live CFMachPortRef of this event tap.
                                unsafe { CGEventTapEnable(port as CFMachPortRef, true) };
                            }
                            return CallbackResult::Keep;
                        }
                        CGEventType::OtherMouseDown | CGEventType::OtherMouseUp => {}
                        _ => return CallbackResult::Keep,
                    }

                    let number =
                        event.get_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER);
                    let Some(button) = MouseButton::from_macos_button(number) else {
                        return CallbackResult::Keep;
                    };
                    let down = matches!(event_type, CGEventType::OtherMouseDown);
                    let modifiers = if down {
                        cg_modifiers(event.get_flags())
                    } else {
                        0
                    };
                    dispatch_cb
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .on_button(button, down, modifiers);
                    CallbackResult::Keep
                },
            ) {
                Ok(tap) => tap,
                Err(()) => {
                    let _ = ready.send(Err(
                        "Couldn't watch mouse buttons (accessibility permission may be required)"
                            .to_string(),
                    ));
                    return;
                }
            };

            let Ok(loop_source) = tap.mach_port().create_runloop_source(0) else {
                let _ = ready.send(Err("Couldn't create mouse event tap run loop source".into()));
                return;
            };

            tap_port.store(
                tap.mach_port().as_concrete_TypeRef() as *mut c_void,
                Ordering::Release,
            );

            let run_loop = CFRunLoop::get_current();
            // SAFETY: `kCFRunLoopCommonModes` is a CoreFoundation constant.
            run_loop.add_source(&loop_source, unsafe { kCFRunLoopCommonModes });
            tap.enable();

            let mut observer_context = CFRunLoopObserverContext {
                version: 0,
                info: &ready as *const _ as *mut c_void,
                retain: None,
                release: None,
                copyDescription: None,
            };
            // SAFETY: `observer_context.info` points to `ready` on this stack
            // frame and `observer` is removed before `ready` goes out of scope.
            let observer = unsafe {
                CFRunLoopObserver::wrap_under_create_rule(CFRunLoopObserverCreate(
                    kCFAllocatorDefault,
                    kCFRunLoopBeforeWaiting,
                    false as Boolean,
                    0,
                    on_run_loop_ready,
                    &mut observer_context,
                ))
            };
            // SAFETY: `kCFRunLoopDefaultMode` is a CoreFoundation constant.
            run_loop.add_observer(&observer, unsafe { kCFRunLoopDefaultMode });

            CFRunLoop::run_current();

            // SAFETY: CoreFoundation mode constants.
            unsafe {
                run_loop.remove_observer(&observer, kCFRunLoopDefaultMode);
                run_loop.remove_source(&loop_source, kCFRunLoopCommonModes);
            }
            tap_port.store(std::ptr::null_mut(), Ordering::Release);
            drop(tap);
            dispatch
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .drain_pressed();
        })
        .map_err(|e| format!("Couldn't start the mouse event tap thread: {e}"))?;

    match installed.recv() {
        Ok(Ok(run_loop)) => {
            info!("Watching mouse buttons for shortcuts");
            Ok(PlatformHook {
                run_loop,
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
            let error = "The mouse event tap thread stopped".to_string();
            error!("{error}");
            Err(error)
        }
    }
}

thread_local! {
    static CAPTURE_MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Installs a local AppKit monitor for `OtherMouseDown` while a shortcut field
/// in Settings is waiting for input, because WKWebView does not forward side
/// buttons (buttonNumber >= 3) to DOM `mousedown`.
pub(super) fn start_capture(app: &AppHandle) {
    let app_handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || {
        CAPTURE_MONITOR.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_some() {
                return;
            }
            let emitter = app_handle.clone();
            let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: AppKit hands the block a valid NSEvent reference.
                let event_ref = unsafe { event.as_ref() };
                let Some(button) = MouseButton::from_macos_button(event_ref.buttonNumber() as i64)
                else {
                    return event.as_ptr();
                };
                let modifiers = ns_modifiers(event_ref.modifierFlags());
                let shortcut = MouseShortcut { modifiers, button }.format_binding();
                let _ = emitter.emit_to(
                    crate::settings_window::MAIN_WINDOW,
                    MOUSE_SHORTCUT_CAPTURED_EVENT,
                    shortcut,
                );
                // Swallow the local event during capture so WKWebView does not
                // also deliver a duplicate middle-click or navigate back/forward.
                std::ptr::null_mut()
            });
            // SAFETY: called on the main thread; monitor is removed in `stop_capture`.
            *slot = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::OtherMouseDown,
                    &handler,
                )
            };
        });
    }) {
        warn!("Couldn't start local mouse capture monitor: {error}");
    }
}

/// Removes the local AppKit capture monitor if active.
pub(super) fn stop_capture(app: &AppHandle) {
    if let Err(error) = app.run_on_main_thread(|| {
        CAPTURE_MONITOR.with(|slot| {
            if let Some(monitor) = slot.borrow_mut().take() {
                // SAFETY: `monitor` was returned by `addLocalMonitorForEventsMatchingMask_handler`.
                unsafe { NSEvent::removeMonitor(&monitor) };
            }
        });
    }) {
        warn!("Couldn't stop local mouse capture monitor: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cg_modifiers_reads_only_standard_modifier_flags() {
        assert_eq!(cg_modifiers(CGEventFlags::CGEventFlagNull), 0);
        // CapsLock and SecondaryFn must not prevent a bare mouse shortcut from matching.
        assert_eq!(
            cg_modifiers(
                CGEventFlags::CGEventFlagAlphaShift | CGEventFlags::CGEventFlagSecondaryFn
            ),
            0
        );
        assert_eq!(
            cg_modifiers(CGEventFlags::CGEventFlagControl | CGEventFlags::CGEventFlagAlternate),
            CONTROL | ALT
        );
        assert_eq!(
            cg_modifiers(
                CGEventFlags::CGEventFlagControl
                    | CGEventFlags::CGEventFlagShift
                    | CGEventFlags::CGEventFlagAlternate
                    | CGEventFlags::CGEventFlagCommand
            ),
            CONTROL | SHIFT | ALT | SUPER
        );
    }

    #[test]
    fn ns_modifiers_reads_only_standard_modifier_flags() {
        assert_eq!(ns_modifiers(NSEventModifierFlags::empty()), 0);
        assert_eq!(
            ns_modifiers(NSEventModifierFlags::CapsLock | NSEventModifierFlags::Function),
            0
        );
        assert_eq!(
            ns_modifiers(NSEventModifierFlags::Control | NSEventModifierFlags::Option),
            CONTROL | ALT
        );
        assert_eq!(
            ns_modifiers(
                NSEventModifierFlags::Control
                    | NSEventModifierFlags::Shift
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Command
            ),
            CONTROL | SHIFT | ALT | SUPER
        );
    }
}
