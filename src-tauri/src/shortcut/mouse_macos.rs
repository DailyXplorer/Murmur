//! macOS global mouse hook (`CGEventTap`, listen-only) and local capture
//! monitor for Settings shortcut recording.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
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
use tauri::{AppHandle, Emitter, Manager};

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

/// Generation token for one local mouse-capture session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureToken(u64);

/// Coordinates start/stop ordering across threads so a queued main-thread
/// install never outlives a later stop, and a delayed stop never removes a
/// monitor started afterwards. Odd states are active, even states are stopped.
struct CaptureGate(AtomicU64);

impl CaptureGate {
    const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    fn begin(&self) -> CaptureToken {
        let mut current = self.0.load(Ordering::Acquire);
        loop {
            let next = if current & 1 == 0 {
                current.wrapping_add(1)
            } else {
                current.wrapping_add(2)
            };
            match self
                .0
                .compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return CaptureToken(next),
                Err(actual) => current = actual,
            }
        }
    }

    fn stop(&self) {
        let mut current = self.0.load(Ordering::Acquire);
        loop {
            let next = if current & 1 == 0 {
                current.wrapping_add(2)
            } else {
                current.wrapping_add(1)
            };
            match self
                .0
                .compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return,
                Err(actual) => current = actual,
            }
        }
    }

    fn cancel_if_current(&self, token: CaptureToken) {
        let _ = self.0.compare_exchange(
            token.0,
            token.0.wrapping_add(1),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    fn is_current(&self, token: CaptureToken) -> bool {
        token.0 & 1 == 1 && self.0.load(Ordering::Acquire) == token.0
    }

    fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Acquire) & 1 == 0
    }
}

fn apply_capture_install<M>(
    gate: &CaptureGate,
    token: CaptureToken,
    slot: &mut Option<M>,
    window_open: bool,
    install: impl FnOnce() -> Option<M>,
    remove: impl FnOnce(M),
) {
    if !window_open {
        gate.cancel_if_current(token);
        if gate.is_stopped() {
            if let Some(monitor) = slot.take() {
                remove(monitor);
            }
        }
        return;
    }
    if !gate.is_current(token) || slot.is_some() {
        return;
    }
    let Some(monitor) = install() else {
        return;
    };
    if gate.is_current(token) {
        *slot = Some(monitor);
    } else {
        remove(monitor);
    }
}

fn apply_capture_stop<M>(gate: &CaptureGate, slot: &mut Option<M>, remove: impl FnOnce(M)) {
    if !gate.is_stopped() {
        return;
    }
    if let Some(monitor) = slot.take() {
        remove(monitor);
    }
}

static CAPTURE_GATE: CaptureGate = CaptureGate::new();

thread_local! {
    static CAPTURE_MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Reserves a capture session before global shortcuts are suspended so a stop
/// triggered in the meantime (such as Settings closing) cancels the install.
pub(super) fn begin_capture() -> CaptureToken {
    CAPTURE_GATE.begin()
}

/// Installs a local AppKit monitor for `OtherMouseDown` while a shortcut field
/// in Settings is waiting for input, because WKWebView does not forward side
/// buttons (buttonNumber >= 3) to DOM `mousedown`.
pub(super) fn start_capture(app: &AppHandle, token: CaptureToken) {
    if !CAPTURE_GATE.is_current(token) {
        return;
    }
    let app_handle = app.clone();
    if let Err(error) = app.run_on_main_thread(move || {
        let window_open = app_handle
            .get_webview_window(crate::settings_window::MAIN_WINDOW)
            .is_some();
        CAPTURE_MONITOR.with(|slot| {
            let mut slot = slot.borrow_mut();
            apply_capture_install(
                &CAPTURE_GATE,
                token,
                &mut slot,
                window_open,
                || {
                    let emitter = app_handle.clone();
                    let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                        // SAFETY: AppKit hands the block a valid NSEvent reference.
                        let event_ref = unsafe { event.as_ref() };
                        let Some(button) =
                            MouseButton::from_macos_button(event_ref.buttonNumber() as i64)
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
                    unsafe {
                        NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                            NSEventMask::OtherMouseDown,
                            &handler,
                        )
                    }
                },
                |monitor| {
                    // SAFETY: `monitor` was returned by `addLocalMonitorForEventsMatchingMask_handler`.
                    unsafe { NSEvent::removeMonitor(&monitor) };
                },
            );
        });
    }) {
        warn!("Couldn't start local mouse capture monitor: {error}");
    }
}

/// Cancels any pending capture install and removes the local AppKit capture
/// monitor if active.
pub(super) fn stop_capture(app: &AppHandle) {
    CAPTURE_GATE.stop();
    if let Err(error) = app.run_on_main_thread(|| {
        CAPTURE_MONITOR.with(|slot| {
            let mut slot = slot.borrow_mut();
            apply_capture_stop(&CAPTURE_GATE, &mut slot, |monitor| {
                // SAFETY: `monitor` was returned by `addLocalMonitorForEventsMatchingMask_handler`.
                unsafe { NSEvent::removeMonitor(&monitor) };
            });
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

    #[test]
    fn stop_before_queued_install_prevents_stale_monitor() {
        let gate = CaptureGate::new();
        let mut slot: Option<usize> = None;
        let mut installs = 0usize;
        let mut removes = 0usize;

        let token = gate.begin();
        gate.stop();

        // Even if the stop closure ran first and the queued install runs later,
        // no stale monitor is installed.
        apply_capture_stop(&gate, &mut slot, |_| removes += 1);
        apply_capture_install(
            &gate,
            token,
            &mut slot,
            true,
            || {
                installs += 1;
                Some(installs)
            },
            |_| removes += 1,
        );

        assert_eq!(installs, 0);
        assert_eq!(removes, 0);
        assert_eq!(slot, None);
    }

    #[test]
    fn stop_during_install_removes_monitor_immediately() {
        let gate = CaptureGate::new();
        let mut slot: Option<usize> = None;
        let mut installs = 0usize;
        let mut removes = 0usize;

        let token = gate.begin();
        apply_capture_install(
            &gate,
            token,
            &mut slot,
            true,
            || {
                installs += 1;
                gate.stop();
                Some(installs)
            },
            |_| removes += 1,
        );

        assert_eq!(installs, 1);
        assert_eq!(removes, 1);
        assert_eq!(slot, None);
    }

    #[test]
    fn stale_stop_does_not_remove_monitor_from_later_start() {
        let gate = CaptureGate::new();
        let mut slot: Option<usize> = None;
        let mut installs = 0usize;
        let mut removes = 0usize;

        let first = gate.begin();
        apply_capture_install(
            &gate,
            first,
            &mut slot,
            true,
            || {
                installs += 1;
                Some(installs)
            },
            |_| removes += 1,
        );
        assert_eq!(slot, Some(1));

        // Stop requested, then a new capture starts before the stop closure runs.
        gate.stop();
        let second = gate.begin();

        apply_capture_stop(&gate, &mut slot, |_| removes += 1);
        assert_eq!(slot, Some(1));
        assert_eq!(removes, 0);

        apply_capture_install(
            &gate,
            second,
            &mut slot,
            true,
            || {
                installs += 1;
                Some(installs)
            },
            |_| removes += 1,
        );
        assert_eq!(installs, 1);
        assert_eq!(slot, Some(1));

        // Stopping the second capture removes the monitor.
        gate.stop();
        apply_capture_stop(&gate, &mut slot, |_| removes += 1);
        assert_eq!(removes, 1);
        assert_eq!(slot, None);
    }

    #[test]
    fn closed_window_skips_install_and_clears_active_state() {
        let gate = CaptureGate::new();
        let mut slot: Option<usize> = None;
        let mut installs = 0usize;
        let mut removes = 0usize;

        let token = gate.begin();
        apply_capture_install(
            &gate,
            token,
            &mut slot,
            false,
            || {
                installs += 1;
                Some(installs)
            },
            |_| removes += 1,
        );

        assert_eq!(installs, 0);
        assert_eq!(removes, 0);
        assert_eq!(slot, None);
        assert!(gate.is_stopped());
    }
}
