//! Learns custom words when the user fixes the same misheard word twice.
//!
//! After a dictation is pasted into a text field, Murmur watches only that
//! field for a few minutes and extracts word-level replacements (ignoring
//! sentences, rewrites over 60 % of the text, and secure fields). Only word
//! pairs and their counts are stored; sentences are never stored. After the
//! second identical fix, Murmur offers to add the word (or adds it directly,
//! according to `learn_words_mode`).

mod diff;
mod gate;
mod observer;
mod store;

#[cfg(test)]
mod tests;

use diff::Correction;
use gate::{Gate, Ticket};
use log::{debug, warn};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use store::CorrectionStore;
use tauri::{AppHandle, Emitter, Manager};

use crate::settings::{self, LearnWordsMode, MAX_CUSTOM_WORDS, MAX_CUSTOM_WORD_CHARS};

const STORE_FILE_NAME: &str = "correction_counts.json";

static STORE: Mutex<Option<CorrectionStore>> = Mutex::new(None);
static GATE: Gate = Gate::new();

/// Starts watching the focused text field after a paste, unless learning is off.
pub fn watch_pasted_text(app: &AppHandle, inserted: String) {
    let Some(ticket) =
        GATE.start_watch(|| settings::get_settings(app).learn_words_mode == LearnWordsMode::Off)
    else {
        return;
    };
    observer::watch_pasted_text(app, inserted, ticket);
}

/// Ends the current watch. The next dictation calls this before it starts,
/// so its own paste is never mistaken for a user edit.
pub fn stop_observing() {
    GATE.stop_watch();
}

fn is_watching(ticket: &Ticket) -> bool {
    GATE.is_watching(ticket)
}

/// Saves `mode`. Turning learning Off stops the watch and any correction in
/// flight before this returns; a failed save changes nothing and is returned.
pub fn set_mode(app: &AppHandle, mode: LearnWordsMode) -> Result<(), String> {
    let save = || {
        settings::update_settings_checked(app, |value| {
            value.learn_words_mode = mode;
            Ok(())
        })
    };
    if mode != LearnWordsMode::Off {
        return save();
    }
    GATE.turn_off(save)?;
    crate::overlay::clear_word_suggestions(app);
    Ok(())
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

fn record_corrections(app: &AppHandle, ticket: &Ticket, corrections: Vec<Correction>) {
    if corrections.is_empty() {
        return;
    }
    // Under the gate: turning Off waits for this to finish, and a correction
    // read before Off never takes effect after it.
    GATE.commit(ticket, || deliver_corrections(app, &corrections));
}

fn deliver_corrections(app: &AppHandle, corrections: &[Correction]) {
    let current = settings::get_settings(app);
    if current.learn_words_mode == LearnWordsMode::Off {
        return;
    }
    let due = with_store(app, |store| {
        store.record(corrections, &current.custom_words);
        (store.due(&current.custom_words), true)
    });
    if due.is_empty() {
        return;
    }
    debug!(
        "Correction learning: {} word(s) reached threshold",
        due.len()
    );
    let delivered: Vec<String> = due
        .into_iter()
        .filter(|word| match current.learn_words_mode {
            LearnWordsMode::Off => false,
            LearnWordsMode::Suggest => crate::overlay::show_word_suggestion(app, word.clone()),
            LearnWordsMode::Auto => match add_custom_word(app, word) {
                Ok(_) => true,
                Err(error) => {
                    warn!("Failed to add learned custom word: {error}");
                    false
                }
            },
        })
        .collect();
    if !delivered.is_empty() {
        with_store(app, |store| {
            for word in &delivered {
                store.delivered(word);
            }
            ((), true)
        });
    }
}

/// Whether learning is on, for a suggestion about to show.
pub fn is_on(app: &AppHandle) -> bool {
    settings::get_settings(app).learn_words_mode != LearnWordsMode::Off
}

/// Adds `word` to `custom_words` when the user accepts a suggestion (or in Auto
/// mode). Returns `Ok(true)` if the word was added, `Ok(false)` if it was
/// already present, and an error when the list is full.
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
    let added = settings::update_settings_checked(app, |value| {
        let mut next = value.custom_words.clone();
        if !push_custom_word(&mut next, &normalized)? {
            return Ok(false);
        }
        settings::validate_custom_words(&next)?;
        value.custom_words = next;
        Ok(true)
    })?;
    if added {
        let _ = app.emit(
            "settings-changed",
            serde_json::json!({ "setting": "custom_words" }),
        );
    }
    Ok(added)
}

/// Appends `word` to `words`. `Ok(false)` when it is already there; an
/// error when the list is full, so the caller never reports a word as added.
fn push_custom_word(words: &mut Vec<String>, word: &str) -> Result<bool, String> {
    if words.iter().any(|known| known == word) {
        return Ok(false);
    }
    if words.len() >= MAX_CUSTOM_WORDS {
        return Err(format!(
            "The custom word list is full ({MAX_CUSTOM_WORDS} words)"
        ));
    }
    words.push(word.to_string());
    Ok(true)
}
