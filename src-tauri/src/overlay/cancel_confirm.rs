//! Confirmation prompt shown on the dictation overlay when the user presses
//! the cancel shortcut once during a long dictation.

use super::*;
use crate::tray_i18n::TrayStrings;

/// Bumped by every show/clear of the cancel confirmation prompt and by every
/// dictation overlay state change, so a stale prompt never overwrites a newer
/// state without cancelling an in-flight `show_overlay_state`.
pub(super) static CANCEL_CONFIRM_EPOCH: AtomicU64 = AtomicU64::new(0);

/// Localized cancel confirmation prompt, naming the configured cancel
/// shortcut (default `"escape"` -> `"Escape"`, `"Échap"`, `"Esc"`, …).
pub(super) fn prompt_message(shortcut: &str, strings: &TrayStrings) -> String {
    let binding = if shortcut.trim().is_empty() {
        "escape"
    } else {
        shortcut
    };
    let label = format_shortcut(binding, strings);
    strings
        .overlay_confirm_cancel
        .replace("{{shortcut}}", &label)
}

#[cfg(target_os = "windows")]
fn platform_modifier(part: &str) -> Option<&'static str> {
    match part {
        "ctrl" | "control" => Some("Ctrl"),
        "alt" | "option" => Some("Alt"),
        "super" | "command" | "cmd" | "meta" | "win" | "windows" => Some("Win"),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn platform_modifier(part: &str) -> Option<&'static str> {
    match part {
        "ctrl" | "control" => Some("Control"),
        "alt" | "option" => Some("Option"),
        "super" | "command" | "cmd" | "meta" => Some("Command"),
        _ => None,
    }
}

fn format_shortcut(shortcut: &str, strings: &TrayStrings) -> String {
    shortcut
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let lower = part.to_ascii_lowercase();
            if let Some(name) = platform_modifier(&lower) {
                return name.to_string();
            }
            if let Some(localized) = strings.key_name(&lower) {
                return localized.to_string();
            }
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

/// Whether a queued show or clear of the cancel confirmation prompt still
/// applies to the dictation on screen.
pub(super) fn cancel_confirm_reaches(
    confirm_epoch: u64,
    current_confirm_epoch: u64,
    opened: DictationEpoch,
    recording: DictationEpoch,
    dictation_showing: bool,
    has_notice: bool,
) -> bool {
    confirm_epoch == current_confirm_epoch
        && !has_notice
        && reaches(opened, recording, dictation_showing)
}

/// Shows the "Press Escape again to cancel" prompt beside the dictation orb,
/// widening the overlay window if needed while keeping it non-interactive.
pub fn show_cancel_confirm_overlay(app_handle: &AppHandle) {
    let settings = settings::get_settings(app_handle);
    if settings.overlay_style == OverlayStyle::None {
        return;
    }
    let strings = get_tray_translations(Some(settings.app_language));
    let shortcut = settings
        .bindings
        .get("cancel")
        .map(|binding| binding.current_binding.as_str())
        .unwrap_or("escape");
    let message = prompt_message(shortcut, &strings);
    let opened = recording_epoch();
    let confirm_epoch = CANCEL_CONFIRM_EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = app_handle.clone();
    let _ = app_handle.run_on_main_thread(move || {
        if !cancel_confirm_reaches(
            confirm_epoch,
            CANCEL_CONFIRM_EPOCH.load(Ordering::SeqCst),
            opened,
            recording_epoch(),
            DICTATION_SHOWING.load(Ordering::SeqCst),
            notice_showing(),
        ) {
            return;
        }
        let Some(window) = handle.get_webview_window("recording_overlay") else {
            return;
        };
        let needs_resize = current_overlay_logical_size(&window)
            .is_none_or(|(width, _)| width < LIVE_TEXT_OVERLAY_WIDTH - 0.5);
        if needs_resize
            && present_overlay_window(
                &handle,
                "confirm-cancel",
                LIVE_TEXT_OVERLAY_WIDTH,
                ORB_OVERLAY_SIZE,
                false,
            )
            .is_none()
        {
            return;
        }
        let _ = window.emit("dictation-cancel-confirm", Some(message));
    });
}

/// Clears the cancel confirmation prompt and restores the dictation window's
/// usual size when the confirmation window expires without a second press.
pub fn clear_cancel_confirm_overlay(app_handle: &AppHandle) {
    let settings = settings::get_settings(app_handle);
    if settings.overlay_style == OverlayStyle::None {
        return;
    }
    let (target_width, target_height) = dictation_window_size(&settings);
    let opened = recording_epoch();
    let confirm_epoch = CANCEL_CONFIRM_EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = app_handle.clone();
    let _ = app_handle.run_on_main_thread(move || {
        if !cancel_confirm_reaches(
            confirm_epoch,
            CANCEL_CONFIRM_EPOCH.load(Ordering::SeqCst),
            opened,
            recording_epoch(),
            DICTATION_SHOWING.load(Ordering::SeqCst),
            notice_showing(),
        ) {
            return;
        }
        let Some(window) = handle.get_webview_window("recording_overlay") else {
            return;
        };
        let _ = window.emit("dictation-cancel-confirm", Option::<String>::None);
        let needs_resize = current_overlay_logical_size(&window)
            .is_none_or(|(width, _)| (width - target_width).abs() > 0.5);
        if needs_resize {
            let _ =
                present_overlay_window(&handle, "dictation", target_width, target_height, false);
        }
    });
}
