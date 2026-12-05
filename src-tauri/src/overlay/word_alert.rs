//! The muted meeting's alert: someone on the call said one of the alert
//! words (`meetings::mute`). A fitted pill with Unmute, the one way the
//! alert reaches the user.

use super::*;

const WORD_ALERT_DISPLAY_TIME: Duration = Duration::from_secs(15);

/// Payload of `show-overlay-word-alert`.
#[derive(Clone, serde::Serialize)]
struct WordAlertLabels {
    note: String,
    unmute: String,
}

/// Whether the alert may take the overlay: only while the sound is still
/// muted (an Unmute may have landed since the word was heard), never from a
/// dictation or from another notice, which it would cut short. A previous
/// alert gives way.
fn word_alert_takes(notice: &Option<Notice>, dictation: bool, muted: bool) -> bool {
    muted && !dictation && matches!(notice, None | Some(Notice::WordAlert))
}

/// Says that `word` was said on the muted call, and returns whether the
/// notice shows. Nothing shows when the overlay is off or busy: the next
/// time the word is said tries again.
pub fn show_word_alert(app_handle: &AppHandle, word: &str) -> bool {
    let settings = settings::get_settings(app_handle);
    if settings.overlay_style == OverlayStyle::None {
        return false;
    }
    let strings = get_tray_translations(Some(settings.app_language));
    let labels = WordAlertLabels {
        note: strings.overlay_word_heard.replace("{{word}}", word),
        unmute: strings.overlay_unmute,
    };
    // Held until the pill is queued, as the cancelled pill does. Unmute
    // stores the flag before it takes this lock to clear the alert, so the
    // mute read here cannot leave a stale pill behind it.
    let mut held = notice();
    if !word_alert_takes(
        &held.current,
        DICTATION_SHOWING.load(Ordering::SeqCst),
        crate::meetings::mute::is_muted(),
    ) {
        log::debug!("Leaving the overlay to what shows over a meeting alert");
        return false;
    }
    held.current = Some(Notice::WordAlert);
    let generation = OVERLAY_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let handle = app_handle.clone();
    let _ = app_handle.run_on_main_thread(move || {
        if OVERLAY_GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        if let Some(window) = present_overlay_window(
            &handle,
            "word-alert",
            COPY_OVERLAY_WIDTH,
            COPY_OVERLAY_HEIGHT,
            true,
        ) {
            let _ = window.emit("show-overlay-word-alert", labels);
        }
    });
    drop(held);
    dismiss_notice_after(app_handle, generation, WORD_ALERT_DISPLAY_TIME, true);
    true
}

/// The sound is back: the alert, if it shows, has nothing left to offer.
pub fn clear_word_alert(app_handle: &AppHandle) {
    let mut held = notice();
    if !matches!(held.current, Some(Notice::WordAlert)) {
        return;
    }
    held.current = None;
    OVERLAY_GENERATION.fetch_add(1, Ordering::SeqCst);
    drop(held);
    settle_overlay(app_handle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alert_never_covers_a_dictation_or_another_notice() {
        assert!(word_alert_takes(&None, false, true));
        assert!(word_alert_takes(&Some(Notice::WordAlert), false, true));
        assert!(!word_alert_takes(&None, true, true));
        assert!(!word_alert_takes(&Some(Notice::Cancelled), false, true));
        assert!(!word_alert_takes(&Some(Notice::Error), false, true));
    }

    #[test]
    fn no_alert_once_the_sound_is_back() {
        assert!(!word_alert_takes(&None, false, false));
        assert!(!word_alert_takes(&Some(Notice::WordAlert), false, false));
    }

    #[test]
    fn a_dictation_replaces_the_alert() {
        let mut notice = Some(Notice::WordAlert);
        assert!(dictation_takes_overlay(&mut notice, "transcribing"));
        assert!(notice.is_none());
    }
}
