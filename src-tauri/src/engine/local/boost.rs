//! The words the local model listens for: the user's custom words first, then
//! up to `MAX_SCREEN_TERMS` uncommon terms visible in the frontmost window at
//! lower priority. The helper holds screen terms to a closer spelling match
//! (0.75 against FluidAudio's 0.50–0.55 for custom words) so they never replace
//! everyday speech ("table" -> "Tableau" is 0.71, "lazy dog" -> "Datadog" is
//! 0.57, while "use settings store" -> "useSettingsStore" is 1.0).

use crate::window_names::MAX_SCREEN_TERMS;
use std::collections::HashSet;
use std::fmt;

/// FluidAudio rates vocabulary boosting excellent up to 50 terms.
pub const MAX_BOOST_TERMS: usize = 50;

/// Shorter terms cause false replacements, such as "or" heard as "VR".
const MIN_TERM_CHARS: usize = 3;

/// What one dictation listens for. A term appears in one list only: a custom
/// word always stays in `words` even when it also appears on screen.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct BoostTerms {
    /// The user's custom words, boosted at full priority.
    pub words: Vec<String>,
    /// Uncommon terms read from the frontmost window, held to a closer match.
    pub screen: Vec<String>,
}

impl BoostTerms {
    pub const EMPTY: Self = Self {
        words: Vec::new(),
        screen: Vec::new(),
    };

    pub fn empty() -> &'static Self {
        static EMPTY: BoostTerms = BoostTerms::EMPTY;
        &EMPTY
    }

    pub fn len(&self) -> usize {
        self.words.len() + self.screen.len()
    }
}

/// Counts only, so a stray `{:?}` never logs on-screen or custom terms.
impl fmt::Debug for BoostTerms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoostTerms")
            .field("words", &self.words.len())
            .field("screen", &self.screen.len())
            .finish()
    }
}

/// The custom words first (up to `MAX_BOOST_TERMS`), then the on-screen terms
/// they leave room for (up to `MAX_SCREEN_TERMS`).
pub fn boost_terms(custom_words: &[String], screen_terms: &[String]) -> BoostTerms {
    let mut seen = HashSet::new();
    let mut usable = |terms: &[String], room: usize| -> Vec<String> {
        terms
            .iter()
            .map(|term| term.trim())
            .filter(|term| term.chars().count() >= MIN_TERM_CHARS)
            .filter(|term| seen.insert(term.to_lowercase()))
            .take(room)
            .map(str::to_string)
            .collect()
    };
    let words = usable(custom_words, MAX_BOOST_TERMS);
    let screen_room = (MAX_BOOST_TERMS - words.len()).min(MAX_SCREEN_TERMS);
    let screen = usable(screen_terms, screen_room);
    BoostTerms { words, screen }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn the_custom_words_keep_their_order() {
        assert_eq!(
            boost_terms(&strings(&["Siobhán", "Kubernetes", "Nguyen"]), &[]).words,
            ["Siobhán", "Kubernetes", "Nguyen"]
        );
    }

    #[test]
    fn a_term_seen_in_any_case_is_kept_once_as_first_written() {
        assert_eq!(
            boost_terms(
                &strings(&["Siobhán", "SIOBHÁN", "siobhán", "Nguyen", "nguyen"]),
                &strings(&["useSettingsStore", "USESETTINGSSTORE"])
            ),
            BoostTerms {
                words: strings(&["Siobhán", "Nguyen"]),
                screen: strings(&["useSettingsStore"]),
            }
        );
    }

    #[test]
    fn a_screen_term_that_is_also_a_custom_word_stays_at_custom_word_priority() {
        assert_eq!(
            boost_terms(
                &strings(&["useSettingsStore"]),
                &strings(&["AudioRecordingManager", "usesettingsstore", "SQLite"])
            ),
            BoostTerms {
                words: strings(&["useSettingsStore"]),
                screen: strings(&["AudioRecordingManager", "SQLite"]),
            }
        );
    }

    #[test]
    fn terms_under_three_characters_are_dropped_and_spaces_trimmed() {
        assert_eq!(
            boost_terms(
                &strings(&["AI", " Zoë ", "", "Bo", "Q3", "Ana"]),
                &strings(&["UX", " useSettingsStore "])
            ),
            BoostTerms {
                words: strings(&["Zoë", "Ana"]),
                screen: strings(&["useSettingsStore"]),
            }
        );
    }

    #[test]
    fn screen_terms_are_capped_at_24_and_never_displace_custom_words() {
        let screen: Vec<String> = (0..40).map(|i| format!("Symbol{i}")).collect();
        let terms = boost_terms(&[], &screen);
        assert_eq!(terms.screen, screen[..MAX_SCREEN_TERMS]);

        let custom: Vec<String> = (0..35).map(|i| format!("Custom{i}")).collect();
        let terms = boost_terms(&custom, &screen);
        assert_eq!(terms.words, custom);
        assert_eq!(terms.screen, screen[..MAX_BOOST_TERMS - 35]);

        let full: Vec<String> = (0..80).map(|i| format!("Custom{i}")).collect();
        let terms = boost_terms(&full, &screen);
        assert_eq!(terms.words, full[..MAX_BOOST_TERMS]);
        assert!(terms.screen.is_empty());
    }

    #[test]
    fn debug_formatting_logs_only_counts_never_terms() {
        let terms = boost_terms(
            &strings(&["SecretCustomWord"]),
            &strings(&["SecretScreenSymbol"]),
        );
        let formatted = format!("{terms:?}");
        assert!(!formatted.contains("SecretCustomWord"));
        assert!(!formatted.contains("SecretScreenSymbol"));
        assert!(formatted.contains("words: 1") && formatted.contains("screen: 1"));
    }
}
