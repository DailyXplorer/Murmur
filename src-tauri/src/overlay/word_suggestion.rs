use super::*;
use std::collections::VecDeque;

const DISPLAY_TIME: Duration = Duration::from_secs(12);
const MAX_PENDING_SUGGESTIONS: usize = 5;

/// Payload of `show-overlay-word-suggestion`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
struct WordSuggestionLabels {
    word: String,
    prompt: String,
    add: String,
    added: String,
    dismiss: String,
}

fn enqueue_pending(pending: &mut VecDeque<String>, word: String) {
    if pending.iter().any(|queued| queued == &word) {
        return;
    }
    if pending.len() >= MAX_PENDING_SUGGESTIONS {
        pending.pop_front();
    }
    pending.push_back(word);
}

/// Shows a pill offering to add `word` to Custom words, or queues it behind a
/// dictation or another notice. Returns false, showing nothing, when the
/// overlay is disabled, so the word can be offered again later.
pub fn show_word_suggestion(app_handle: &AppHandle, word: String) -> bool {
    if settings::get_settings(app_handle).overlay_style == OverlayStyle::None {
        return false;
    }
    let handle = app_handle.clone();
    app_handle
        .run_on_main_thread(move || {
            let style = settings::get_settings(&handle).overlay_style;
            // Learning turned Off after this was sent: `clear_word_suggestions`
            // may already have run, so check again here.
            if style == OverlayStyle::None || !crate::learn_words::is_on(&handle) {
                return;
            }
            let mut held = notice();
            if matches!(&held.current, Some(Notice::WordSuggestion { word: current }) if current == &word)
            {
                return;
            }
            if held.current.is_some() || DICTATION_SHOWING.load(Ordering::SeqCst) {
                enqueue_pending(&mut held.pending_word_suggestions, word);
                return;
            }
            present(&handle, &mut held, word);
        })
        .is_ok()
}

/// Clears any queued or active word suggestion (e.g. when the user turns off
/// correction learning).
pub fn clear_word_suggestions(app_handle: &AppHandle) {
    let handle = app_handle.clone();
    let _ = app_handle.run_on_main_thread(move || {
        let mut held = notice();
        held.pending_word_suggestions.clear();
        if matches!(held.current, Some(Notice::WordSuggestion { .. })) {
            held.current = None;
            OVERLAY_GENERATION.fetch_add(1, Ordering::SeqCst);
            drop(held);
            settle_overlay(&handle);
        }
    });
}

pub(super) fn show_pending(
    app_handle: &AppHandle,
    notices: &mut Notices,
    style: OverlayStyle,
) -> bool {
    if style == OverlayStyle::None {
        notices.pending_word_suggestions.clear();
        return false;
    }
    let Some(word) = notices.pending_word_suggestions.pop_front() else {
        return false;
    };
    present(app_handle, notices, word)
}

fn present(app_handle: &AppHandle, notices: &mut Notices, word: String) -> bool {
    let settings = settings::get_settings(app_handle);
    let strings = get_tray_translations(Some(settings.app_language));
    let labels = WordSuggestionLabels {
        prompt: strings.overlay_suggest_word.replace("{{word}}", &word),
        add: strings.overlay_add_word,
        added: strings.overlay_added_word,
        dismiss: strings.overlay_dismiss_word,
        word: word.clone(),
    };
    notices.current = Some(Notice::WordSuggestion { word });
    let generation = OVERLAY_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(window) = present_overlay_window(
        app_handle,
        "word-suggestion",
        COPY_OVERLAY_WIDTH,
        COPY_OVERLAY_HEIGHT,
        true,
    ) else {
        notices.current = None;
        return false;
    };
    let _ = window.emit("show-overlay-word-suggestion", labels);
    dismiss_notice_after(app_handle, generation, DISPLAY_TIME, true);
    true
}

/// Whether the pill the webview rendered for `rendered` is the suggestion
/// showing now. A click on a pill another word already replaced acts on nothing.
fn is_showing(current: Option<&Notice>, rendered: &str) -> bool {
    matches!(current, Some(Notice::WordSuggestion { word }) if word == rendered)
}

/// Accepts the suggested `word`, adding it to `custom_words`, and lets the pill
/// briefly show "Added" before hiding. An error when `word` is no longer the
/// suggestion showing or the custom-word list is full.
#[tauri::command]
#[specta::specta]
pub fn accept_word_suggestion(app: AppHandle, word: String) -> Result<(), String> {
    if !is_showing(notice().current.as_ref(), &word) {
        return Err("No word suggestion is showing".to_string());
    }
    crate::learn_words::accept_suggestion(&app, &word)?;
    let generation = {
        let held = notice();
        if !matches!(&held.current, Some(Notice::WordSuggestion { word: current }) if current == &word)
        {
            return Ok(());
        }
        OVERLAY_GENERATION.fetch_add(1, Ordering::SeqCst) + 1
    };
    dismiss_notice_after(&app, generation, COPIED_DISPLAY_TIME, false);
    Ok(())
}

/// Dismisses the suggested `word` so Murmur does not offer it again. Does
/// nothing when another word is showing by now, so a second click on a stale
/// pill never dismisses the word queued behind it.
#[tauri::command]
#[specta::specta]
pub fn dismiss_word_suggestion(app: AppHandle, word: String) {
    let dismissed = {
        let mut held = notice();
        if is_showing(held.current.as_ref(), &word) {
            held.current = None;
            OVERLAY_GENERATION.fetch_add(1, Ordering::SeqCst);
            true
        } else {
            false
        }
    };
    if dismissed {
        crate::learn_words::dismiss_suggestion(&app, &word);
        settle_overlay(&app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_deduplicates_and_caps_pending_suggestions() {
        let mut queue = VecDeque::new();
        for index in 0..7 {
            enqueue_pending(&mut queue, format!("Word{index}"));
        }
        enqueue_pending(&mut queue, "Word6".into());
        assert_eq!(queue.len(), MAX_PENDING_SUGGESTIONS);
        assert_eq!(queue.front().map(String::as_str), Some("Word2"));
        assert_eq!(queue.back().map(String::as_str), Some("Word6"));
    }

    #[test]
    fn a_click_on_a_replaced_pill_acts_on_nothing() {
        let showing = Notice::WordSuggestion {
            word: "Kubernetes".into(),
        };
        assert!(is_showing(Some(&showing), "Kubernetes"));
        // The first Dismiss of "Murmur" already let "Kubernetes" show.
        assert!(!is_showing(Some(&showing), "Murmur"));
        assert!(!is_showing(None, "Murmur"));
    }
}
