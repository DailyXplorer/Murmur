//! Muting a meeting's sound while it records, on a Mac. The speakers go
//! quiet while the system audio tap keeps capturing the call
//! (`murmur_system_tap_set_muted`, Core Audio's muted-when-tapped), so the
//! recording and its live transcript go on. While muted, the remote side's
//! live sentences are matched against the alert words
//! (`meeting_alert_words`): the user's name and a few words to watch for.
//! A match shows one quiet overlay notice with Unmute; there is no other
//! notification. The sound comes back on Unmute, when the meeting stops (the
//! tap is destroyed) and when Murmur quits or crashes, since the tap is
//! private to the process.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use log::{info, warn};
use tauri::AppHandle;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use super::live::{LiveEntry, LiveEntryKind};
use super::merge::Track as Source;

/// The same word does not alert again for this long.
const REPEAT_AFTER: Duration = Duration::from_secs(30);

/// A system audio tap runs, so the meeting's sound can be muted.
static TAP_RUNNING: AtomicBool = AtomicBool::new(false);
static MUTED: AtomicBool = AtomicBool::new(false);
static RECENT: Mutex<Option<Recent>> = Mutex::new(None);

/// Lowercase words without accents or punctuation, so "Zoé" matches "zoe,".
fn fold(text: &str) -> Vec<String> {
    text.nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// The alert words, each as the user wrote it and as folded words.
pub(crate) struct Watch {
    phrases: Vec<(String, Vec<String>)>,
}

impl Watch {
    pub(crate) fn new(words: &[String]) -> Self {
        let phrases = words
            .iter()
            .map(|word| (word.trim().to_string(), fold(word)))
            .filter(|(_, folded)| !folded.is_empty())
            .collect();
        Self { phrases }
    }

    /// The first alert word said in `text` as whole words, in its order.
    pub(crate) fn find(&self, text: &str) -> Option<&str> {
        let said = fold(text);
        self.phrases
            .iter()
            .find(|(_, folded)| said.windows(folded.len()).any(|window| window == folded))
            .map(|(word, _)| word.as_str())
    }

    /// The alert word the remote side said in `entries`. The microphone is
    /// the user's own voice, and a gap entry holds no text.
    pub(crate) fn heard_in(&self, entries: &[LiveEntry]) -> Option<&str> {
        entries
            .iter()
            .filter(|entry| entry.source == Source::System && entry.kind == LiveEntryKind::Speech)
            .find_map(|entry| self.find(&entry.text))
    }
}

/// When each word last alerted, so a name said three times in a row shows
/// one notice.
#[derive(Default)]
pub(crate) struct Recent {
    alerted: HashMap<String, Instant>,
}

impl Recent {
    pub(crate) fn admit(&mut self, word: &str, now: Instant) -> bool {
        let key = fold(word).join(" ");
        if self
            .alerted
            .get(&key)
            .is_some_and(|last| now.duration_since(*last) < REPEAT_AFTER)
        {
            return false;
        }
        self.alerted.insert(key, now);
        true
    }
}

fn recent() -> std::sync::MutexGuard<'static, Option<Recent>> {
    RECENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn is_muted() -> bool {
    MUTED.load(Ordering::SeqCst)
}

/// Whether the meeting recording now has sound to mute.
pub fn available() -> bool {
    TAP_RUNNING.load(Ordering::SeqCst)
}

/// The system audio tap started, unmuted.
pub fn tap_started() {
    MUTED.store(false, Ordering::SeqCst);
    TAP_RUNNING.store(true, Ordering::SeqCst);
}

/// The tap is gone, and the speakers play again with it.
pub fn tap_stopped() {
    TAP_RUNNING.store(false, Ordering::SeqCst);
    MUTED.store(false, Ordering::SeqCst);
}

/// Mutes or unmutes the meeting's sound. Unmuting also takes down the
/// alert notice, whose only action it is.
pub fn set(app: &AppHandle, muted: bool) -> Result<(), String> {
    if muted && !available() {
        return Err("No meeting is recording the computer's sound".to_string());
    }
    if muted != is_muted() {
        super::capture::system::set_muted(muted)?;
        MUTED.store(muted, Ordering::SeqCst);
        *recent() = muted.then(Recent::default);
        info!("Meeting sound {}", if muted { "muted" } else { "unmuted" });
    }
    if !muted {
        crate::overlay::clear_word_alert(app);
    }
    crate::utils::update_tray_menu(app, None);
    Ok(())
}

/// The tray item: mutes, or unmutes.
pub fn toggle(app: &AppHandle) {
    if let Err(error) = set(app, !is_muted()) {
        warn!("Cannot change the meeting sound: {error}");
    }
}

/// New live sentences: while muted, the remote side saying an alert word
/// shows the notice.
pub fn heard(app: &AppHandle, entries: &[LiveEntry]) {
    if !is_muted() || entries.is_empty() {
        return;
    }
    let words = crate::settings::get_settings(app).meeting_alert_words;
    let watch = Watch::new(&words);
    let Some(word) = watch.heard_in(entries) else {
        return;
    };
    let admitted = recent()
        .get_or_insert_with(Recent::default)
        .admit(word, Instant::now());
    if admitted {
        crate::overlay::show_word_alert(app, word);
    }
}

#[cfg(test)]
mod tests;
