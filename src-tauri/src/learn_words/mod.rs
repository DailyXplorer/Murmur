//! Learns custom words when the user fixes the same misheard word twice.
//!
//! After a dictation is pasted into a text field, Murmur watches only that
//! field for a few minutes and extracts word-level replacements (ignoring
//! sentences, rewrites over 60 % of the text, and secure fields). Only word
//! pairs and their counts are stored; sentences are never stored. After the
//! second identical fix, Murmur offers to add the word (or adds it directly,
//! according to `learn_words_mode`).

mod diff;
mod observer;
mod store;

#[cfg(test)]
mod tests;

pub use observer::stop_observing;

use diff::Correction;
use log::{debug, warn};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use store::CorrectionStore;
use tauri::{AppHandle, Emitter, Manager};

use crate::settings::{self, LearnWordsMode, MAX_CUSTOM_WORDS, MAX_CUSTOM_WORD_CHARS};

const STORE_FILE_NAME: &str = "correction_counts.json";

static STORE: Mutex<Option<CorrectionStore>> = Mutex::new(None);

/// Starts watching the focused text field after a paste, unless learning is off.
pub fn watch_pasted_text(app: &AppHandle, inserted: String) {
    if settings::get_settings(app).learn_words_mode == LearnWordsMode::Off {
        return;
    }
    observer::watch_pasted_text(app, inserted);
}

fn store_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join(STORE_FILE_NAME))
}

fn with_store<R>(app: &AppHandle, f: impl FnOnce(&mut CorrectionStore) -> (R, bool)) -> R {
    let path = store_path(app);
    let mut guard = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    let store = guard.get_or_insert_with(|| {
        path.as_deref()
            .map(CorrectionStore::load)
            .unwrap_or_default()
    });
    let (result, dirty) = f(store);
    if dirty {
        if let Some(path) = path.as_deref() {
            if let Err(error) = store.save(path) {
                warn!("Failed to save correction counts: {error}");
            }
        }
    }
    result
}

pub(super) fn record_corrections(app: &AppHandle, corrections: Vec<Correction>) {
    if corrections.is_empty() {
        return;
    }
    let current = settings::get_settings(app);
    if current.learn_words_mode == LearnWordsMode::Off {
        return;
    }
    let ready = with_store(app, |store| {
        let ready = store.record(&corrections, &current.custom_words);
        (ready, true)
    });
    if ready.is_empty() {
        return;
    }
    debug!(
        "Correction learning: {} word(s) reached threshold",
        ready.len()
    );
    match current.learn_words_mode {
        LearnWordsMode::Off => {}
        LearnWordsMode::Suggest => {
            for word in ready {
                crate::overlay::show_word_suggestion(app, word);
            }
        }
        LearnWordsMode::Auto => {
            for word in ready {
                if let Err(error) = add_custom_word(app, &word) {
                    warn!("Failed to add learned custom word: {error}");
                }
            }
        }
    }
}

/// Adds `word` to `custom_words` when the user accepts a suggestion (or in Auto
/// mode). Returns `Ok(true)` if the word was added, `Ok(false)` if it was
/// already present or the list is full.
pub fn accept_suggestion(app: &AppHandle, word: &str) -> Result<bool, String> {
    let added = add_custom_word(app, word)?;
    with_store(app, |store| {
        store.clear_word(word);
        ((), true)
    });
    Ok(added)
}

/// Records that the user dismissed `word`, so Murmur does not offer it again.
pub fn dismiss_suggestion(app: &AppHandle, word: &str) {
    with_store(app, |store| {
        store.dismiss(word);
        ((), true)
    });
}

fn add_custom_word(app: &AppHandle, word: &str) -> Result<bool, String> {
    let normalized = word.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() || normalized.chars().count() > MAX_CUSTOM_WORD_CHARS {
        return Err("Invalid custom word".to_string());
    }
    let mut added = false;
    settings::update_settings_checked(app, |value| {
        if value.custom_words.iter().any(|known| known == &normalized)
            || value.custom_words.len() >= MAX_CUSTOM_WORDS
        {
            return Ok(());
        }
        let mut next = value.custom_words.clone();
        next.push(normalized.clone());
        settings::validate_custom_words(&next)?;
        value.custom_words = next;
        added = true;
        Ok(())
    })?;
    if added {
        let _ = app.emit(
            "settings-changed",
            serde_json::json!({ "setting": "custom_words" }),
        );
    }
    Ok(added)
}
