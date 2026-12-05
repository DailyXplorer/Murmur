//! Persistent counter of repeated word-level corrections and dismissed words.
//! Stores word pairs and counts only; sentences are never stored.

use super::diff::Correction;
use crate::durable;
use crate::settings::MAX_CUSTOM_WORD_CHARS;
use log::warn;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;

/// A misheard-to-corrected word pair must be seen twice before Murmur offers
/// (or adds) the word.
pub const REQUIRED_FIXES: u32 = 2;
const MAX_TRACKED_PAIRS: usize = 200;
const MAX_DISMISSED_WORDS: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrackedPair {
    pub heard_as: String,
    pub word: String,
    pub count: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CorrectionStore {
    #[serde(default)]
    pub pairs: Vec<TrackedPair>,
    #[serde(default)]
    pub dismissed: Vec<String>,
}

impl CorrectionStore {
    /// Loads the store from `path`. Missing or unreadable files start empty.
    pub fn load(path: &Path) -> Self {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                warn!("Cannot read correction counts: {error}");
                return Self::default();
            }
        };
        let mut store: Self = match serde_json::from_slice(&bytes) {
            Ok(store) => store,
            Err(error) => {
                warn!("Cannot parse correction counts: {error}");
                return Self::default();
            }
        };
        store.sanitize();
        store
    }

    /// Saves the store to `path` via crash-safe `durable::write`.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        #[cfg(unix)]
        if !path.exists() {
            // Create initially with 0600 so subsequent `durable::write` calls keep it private.
            let _ = durable::create(path, &bytes, 0o600)?;
            return Ok(());
        }
        durable::write(path, &bytes)
    }

    /// Records word-level corrections from one dictation and returns the words
    /// that have now been fixed identically at least [`REQUIRED_FIXES`] times.
    pub fn record(
        &mut self,
        corrections: &[Correction],
        existing_custom_words: &[String],
    ) -> Vec<String> {
        let mut ready = Vec::new();
        for correction in corrections {
            if !is_valid_word(&correction.word) || !is_valid_heard_as(&correction.heard_as) {
                continue;
            }
            if existing_custom_words
                .iter()
                .any(|known| known == &correction.word)
            {
                continue;
            }
            if self.is_dismissed(&correction.word) {
                continue;
            }
            let heard_key = correction.heard_as.to_lowercase();
            let count = if let Some(index) = self
                .pairs
                .iter()
                .position(|pair| pair.heard_as == heard_key && pair.word == correction.word)
            {
                let mut pair = self.pairs.remove(index);
                pair.count = pair.count.saturating_add(1);
                let count = pair.count;
                self.pairs.push(pair);
                count
            } else {
                self.pairs.push(TrackedPair {
                    heard_as: heard_key,
                    word: correction.word.clone(),
                    count: 1,
                });
                1
            };

            if count >= REQUIRED_FIXES {
                self.pairs.retain(|pair| pair.word != correction.word);
                if !ready.iter().any(|word| word == &correction.word) {
                    ready.push(correction.word.clone());
                }
            }
        }

        if self.pairs.len() > MAX_TRACKED_PAIRS {
            let excess = self.pairs.len() - MAX_TRACKED_PAIRS;
            self.pairs.drain(..excess);
        }
        ready
    }

    /// Removes any pending pair counts for `word` (e.g. once added to custom words).
    pub fn clear_word(&mut self, word: &str) {
        self.pairs.retain(|pair| pair.word != word);
    }

    /// Marks `word` as dismissed so Murmur does not suggest it again.
    pub fn dismiss(&mut self, word: &str) {
        self.clear_word(word);
        if !is_valid_word(word) || self.is_dismissed(word) {
            return;
        }
        self.dismissed.push(word.to_string());
        if self.dismissed.len() > MAX_DISMISSED_WORDS {
            let excess = self.dismissed.len() - MAX_DISMISSED_WORDS;
            self.dismissed.drain(..excess);
        }
    }

    pub fn is_dismissed(&self, word: &str) -> bool {
        let lower = word.to_lowercase();
        self.dismissed
            .iter()
            .any(|known| known.to_lowercase() == lower)
    }

    fn sanitize(&mut self) {
        self.pairs.retain(|pair| {
            pair.count > 0
                && pair.count < REQUIRED_FIXES
                && is_valid_word(&pair.word)
                && is_valid_heard_as(&pair.heard_as)
        });
        for pair in &mut self.pairs {
            pair.heard_as = pair.heard_as.to_lowercase();
        }
        if self.pairs.len() > MAX_TRACKED_PAIRS {
            let excess = self.pairs.len() - MAX_TRACKED_PAIRS;
            self.pairs.drain(..excess);
        }
        self.dismissed.retain(|word| is_valid_word(word));
        if self.dismissed.len() > MAX_DISMISSED_WORDS {
            let excess = self.dismissed.len() - MAX_DISMISSED_WORDS;
            self.dismissed.drain(..excess);
        }
    }
}

fn is_valid_word(word: &str) -> bool {
    !word.is_empty()
        && !word.chars().any(char::is_whitespace)
        && word.chars().count() <= MAX_CUSTOM_WORD_CHARS
}

fn is_valid_heard_as(heard_as: &str) -> bool {
    let count = heard_as.split_whitespace().count();
    (1..=2).contains(&count) && heard_as.chars().count() <= MAX_CUSTOM_WORD_CHARS
}
