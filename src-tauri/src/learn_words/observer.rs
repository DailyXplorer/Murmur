//! Watches the single text field Murmur just pasted into for a few minutes,
//! through Accessibility (macOS) or UI Automation (Windows), so repeated
//! word-level fixes can suggest a custom word. Field text stays in this
//! thread's memory: it is never stored or logged, and secure fields are never
//! read.

use super::diff::{self, Correction};
use super::gate::Ticket;
use log::debug;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use tauri::AppHandle;

const SETTLE_DELAY: Duration = Duration::from_millis(300);
const POLL_INTERVAL: Duration = Duration::from_millis(750);
/// Watch the pasted field for three minutes, or until focus leaves, the field
/// clears, or the next dictation starts.
const WATCH_WINDOW: Duration = Duration::from_secs(180);
/// Consecutive identical snapshots required to emit a settled edit while still
/// focused in the field (~3 seconds at POLL_INTERVAL).
const MID_WATCH_SETTLE_POLLS: u32 = 4;
/// Larger fields (whole documents) are skipped so polling stays lightweight.
const MAX_FIELD_CHARS: usize = 100_000;

/// Starts watching the focused field after `inserted` was pasted into it.
/// `ticket` was issued by the gate; the watch ends when it stops being current.
pub(super) fn watch_pasted_text(app: &AppHandle, inserted: String, ticket: Ticket) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Some(fields) = platform_fields() else {
            return;
        };
        watch_with(
            &fields,
            &inserted,
            WatchConfig {
                settle_delay: SETTLE_DELAY,
                poll_interval: POLL_INTERVAL,
                watch_window: WATCH_WINDOW,
            },
            || super::is_watching(&ticket),
            |corrections| {
                super::record_corrections(&app, &ticket, corrections);
            },
        );
    });
}

#[derive(Clone, Copy)]
pub(super) struct WatchConfig {
    pub settle_delay: Duration,
    pub poll_interval: Duration,
    pub watch_window: Duration,
}

/// The fields of the frontmost app, as the platform's accessibility API
/// exposes them.
pub(super) trait Fields {
    type Field;
    /// Whether `text` turns every line break into `\n`, in which case the
    /// pasted text is compared the same way.
    const NORMALIZES_LINE_BREAKS: bool = false;
    /// The keyboard focus of the frontmost app, unless it is a password
    /// field or the app is Murmur or a password manager.
    fn focused(&self) -> Option<Self::Field>;
    fn same(&self, a: &Self::Field, b: &Self::Field) -> bool;
    /// The field's whole text. None for a secure/password field, or one
    /// holding more than `max` chars (UTF-16 units on Windows).
    fn text(&self, field: &Self::Field, max: usize) -> Option<String>;
}

/// Watches the pasted field until focus leaves, the field clears, `is_current`
/// turns false, or `watch_window` expires. Emits settled word-level
/// corrections at most once per `(heard_as, word)` pair per watch.
pub(super) fn watch_with<F: Fields>(
    fields: &F,
    inserted: &str,
    config: WatchConfig,
    mut is_current: impl FnMut() -> bool,
    mut on_corrections: impl FnMut(Vec<Correction>),
) {
    if !is_current() {
        return;
    }
    // The field focused right after the paste is the paste target; one the
    // user moves to during the settle delay is never watched.
    let Some(field) = fields.focused() else {
        debug!("Correction watch: no readable text field focused");
        return;
    };
    if !config.settle_delay.is_zero() {
        std::thread::sleep(config.settle_delay);
    }
    if !is_current() {
        return;
    }
    if !fields
        .focused()
        .is_some_and(|focused| fields.same(&focused, &field))
    {
        debug!("Correction watch: focus left the pasted field");
        return;
    }
    let Some(before) = fields.text(&field, MAX_FIELD_CHARS) else {
        debug!("Correction watch: focused field text unavailable");
        return;
    };
    let inserted = if F::NORMALIZES_LINE_BREAKS {
        normalize_line_breaks(inserted)
    } else {
        inserted.to_string()
    };
    let trimmed = inserted.trim();
    if trimmed.is_empty() || !before.contains(trimmed) {
        debug!("Correction watch: pasted text not found in focused field");
        return;
    }
    let Some(initial_span) = diff::edited_span(&before, trimmed, &before) else {
        return;
    };

    let started = Instant::now();
    let mut still_focused = true;
    let mut stable = initial_span.to_string();
    // The last readable, non-empty span: what the user left in the field.
    let mut latest = stable.clone();
    let mut previous: Option<String> = None;
    let mut unchanged_polls: u32 = 0;
    let mut last_reviewed = trimmed.to_string();
    let mut recorded: HashSet<(String, String)> = HashSet::new();

    while still_focused && started.elapsed() < config.watch_window {
        if !config.poll_interval.is_zero() {
            std::thread::sleep(config.poll_interval);
        }
        if !is_current() {
            break;
        }
        still_focused = fields
            .focused()
            .is_some_and(|focused| fields.same(&focused, &field));
        let Some(snapshot) = fields.text(&field, MAX_FIELD_CHARS) else {
            break;
        };
        let span = match diff::edited_span(&before, trimmed, &snapshot) {
            Some(span) if !span.trim().is_empty() => span.to_string(),
            _ => break,
        };
        latest.clone_from(&span);
        if previous.as_deref() == Some(span.as_str()) {
            unchanged_polls = unchanged_polls.saturating_add(1);
            stable.clone_from(&span);
            if unchanged_polls >= MID_WATCH_SETTLE_POLLS {
                flush_settled(
                    trimmed,
                    &stable,
                    None,
                    &mut last_reviewed,
                    &mut recorded,
                    &mut on_corrections,
                );
            }
        } else {
            unchanged_polls = 1;
            previous = Some(span);
        }
    }

    // A fix the user undid after it settled is not one: only the words the
    // field still holds count. A field cleared (a message sent) keeps the
    // last text it showed.
    flush_settled(
        trimmed,
        &stable,
        Some(&latest),
        &mut last_reviewed,
        &mut recorded,
        &mut on_corrections,
    );
}

/// Line breaks as the Windows field reader returns them.
pub(super) fn normalize_line_breaks(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn flush_settled(
    inserted: &str,
    stable: &str,
    still_in: Option<&str>,
    last_reviewed: &mut String,
    recorded: &mut HashSet<(String, String)>,
    on_corrections: &mut impl FnMut(Vec<Correction>),
) {
    if stable == last_reviewed.as_str() {
        return;
    }
    *last_reviewed = stable.to_string();
    match diff::extract_corrections(inserted, stable) {
        Ok(corrections) => {
            let fresh: Vec<Correction> = corrections
                .into_iter()
                .filter(|correction| {
                    still_in.is_none_or(|text| diff::contains_word(text, &correction.word))
                })
                .filter(|correction| {
                    recorded.insert((correction.heard_as.to_lowercase(), correction.word.clone()))
                })
                .collect();
            if !fresh.is_empty() {
                debug!("Correction watch: recorded {} replacement(s)", fresh.len());
                on_corrections(fresh);
            }
        }
        Err(rejected) => {
            debug!("Correction watch: {rejected}");
        }
    }
}

#[cfg(target_os = "macos")]
struct Accessibility;

#[cfg(target_os = "macos")]
fn platform_fields() -> Option<Accessibility> {
    Some(Accessibility)
}

#[cfg(target_os = "macos")]
impl Fields for Accessibility {
    type Field = crate::accessibility::Element;

    fn focused(&self) -> Option<Self::Field> {
        crate::accessibility::focused_text_element()
    }

    fn same(&self, a: &Self::Field, b: &Self::Field) -> bool {
        a == b
    }

    fn text(&self, field: &Self::Field, max: usize) -> Option<String> {
        if field.is_secure() {
            return None;
        }
        let text = field.string("AXValue")?;
        (text.chars().count() <= max).then_some(text)
    }
}

#[cfg(target_os = "windows")]
fn platform_fields() -> Option<crate::uia::Automation> {
    crate::uia::Automation::new().ok()
}

#[cfg(target_os = "windows")]
impl Fields for crate::uia::Automation {
    type Field = crate::uia::Element;
    const NORMALIZES_LINE_BREAKS: bool = true;

    fn focused(&self) -> Option<Self::Field> {
        let app = crate::uia::frontmost_app()?;
        self.focus_in(app.pid)
            .filter(|focused| !focused.is_secure())
    }

    fn same(&self, a: &Self::Field, b: &Self::Field) -> bool {
        crate::uia::Automation::same(self, a, b)
    }

    /// Re-fetches cached properties first so a field that became a password
    /// field mid-watch is never read. Normalizes line breaks to `\n`.
    fn text(&self, field: &Self::Field, max: usize) -> Option<String> {
        let refreshed = self.refreshed(field)?;
        refreshed.text(max).map(|text| normalize_line_breaks(&text))
    }
}
