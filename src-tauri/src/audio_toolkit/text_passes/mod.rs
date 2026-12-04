//! Instant, deterministic text fixes for English and French dictations:
//! fillers, spoken line breaks, spoken symbols and quote marks on every
//! dictation, spoken punctuation on the ones AI cleanup did not edit, and
//! French punctuation spacing as the last text step before paste. They run
//! only when the language is known, because filler words are real words
//! elsewhere ("um" in Portuguese, "er" in German).

mod breaks;
mod fillers;
mod punctuation;
mod quotes;
mod symbols;
mod typography;
mod words;

use words::Words;

/// Regional typography rules for French dictations, selected from the
/// dictation language code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrenchVariant {
    /// France, Belgium, and unspecified French (`fr`, `fr-FR`, `fr-BE`, `auto`).
    Standard,
    /// Canadian French (`fr-CA`): spaces before `:` and inside `« »` only.
    Canada,
    /// Swiss French (`fr-CH`): U+202F before `?`, `!`, `;`, `:` and inside `« »`.
    Switzerland,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassLanguage {
    En,
    Fr(FrenchVariant),
}

impl PassLanguage {
    /// Standard French (`fr`, `fr-FR`, `fr-BE`, or French detected in `auto`).
    pub const FR: Self = Self::Fr(FrenchVariant::Standard);

    pub(crate) fn is_fr(self) -> bool {
        matches!(self, Self::Fr(_))
    }
}

const EN_STOPWORDS: &[&str] = &["the", "and", "is", "you", "to", "of", "that", "it"];
const FR_STOPWORDS: &[&str] = &[
    "le", "la", "les", "et", "est", "je", "pas", "que", "une", "des",
];

fn french_variant(setting: &str) -> FrenchVariant {
    for part in setting.split(['-', '_']).skip(1) {
        if part.len() == 1 {
            // BCP-47 extension or private-use singleton (`-u-`, `-x-`, …).
            break;
        }
        if part.len() == 2 {
            if part.eq_ignore_ascii_case("ca") {
                return FrenchVariant::Canada;
            }
            if part.eq_ignore_ascii_case("ch") {
                return FrenchVariant::Switzerland;
            }
        }
    }
    FrenchVariant::Standard
}

/// The language from the dictation setting, or in `auto` a stopword vote on
/// the text: at least 3 hits and twice the other side. Any other language,
/// or no clear vote, means no pass.
pub fn detect(setting: &str, text: &str) -> Option<PassLanguage> {
    let primary = setting.split(['-', '_']).next().unwrap_or_default();
    match primary.to_ascii_lowercase().as_str() {
        "en" => return Some(PassLanguage::En),
        "fr" => return Some(PassLanguage::Fr(french_variant(setting))),
        "auto" => {}
        _ => return None,
    }
    let (mut en, mut fr) = (0, 0);
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let word = word.to_lowercase();
        en += usize::from(EN_STOPWORDS.contains(&word.as_str()));
        fr += usize::from(FR_STOPWORDS.contains(&word.as_str()));
    }
    if en >= 3 && en >= 2 * fr {
        Some(PassLanguage::En)
    } else if fr >= 3 && fr >= 2 * en {
        Some(PassLanguage::FR)
    } else {
        None
    }
}

/// Fillers, then spoken line breaks, symbols and quotes. Runs on every
/// dictation before cleanup.
pub fn before_cleanup(text: &str, language: PassLanguage) -> String {
    let mut words = Words::parse(text);
    fillers::remove(&mut words, language);
    breaks::apply(&mut words, language);
    symbols::apply(&mut words, language);
    quotes::apply(&mut words, language);
    words.join()
}

/// Spoken punctuation, for text AI cleanup did not edit. Cleanup reads the
/// same words in context ("trois virgule cinq"), so it never gets this.
pub fn raw_only(text: &str, language: PassLanguage) -> String {
    let mut words = Words::parse(text);
    punctuation::apply(&mut words, language);
    words.join()
}

/// Final typography pass that runs after cleanup (and after `raw_only` when
/// cleanup did not edit the text), right before paste. Currently applies
/// French punctuation spacing only; English text is returned unchanged.
pub fn after_cleanup(text: &str, language: PassLanguage) -> String {
    match language {
        PassLanguage::En => text.to_string(),
        PassLanguage::Fr(variant) => typography::apply(text, variant),
    }
}

const EN_DETERMINERS: &[&str] = &[
    "a", "an", "the", "this", "that", "these", "those", "my", "your", "his", "her", "its", "our",
    "their", "one", "another", "any", "each", "every", "no", "some", "what", "which",
];
const FR_DETERMINERS: &[&str] = &[
    "un", "une", "le", "la", "les", "ce", "cet", "cette", "ces", "mon", "ma", "mes", "ton", "ta",
    "tes", "son", "sa", "ses", "notre", "votre", "leur", "nos", "vos", "leurs", "chaque", "du",
    "des", "quel", "quelle", "aucun", "aucune",
];

/// Words that make a noun phrase out of the command words after them: "a
/// whole new line", "a brand new line", "toute nouvelle ligne". Only words
/// that never end a clause: an adjective like "big" also ends a list item
/// ("big comma small comma tiny"), and "completely" or "tout" end the clause
/// before a real command.
const EN_INTENSIFIERS: &[&str] = &["whole", "brand", "entire"];
const FR_INTENSIFIERS: &[&str] = &["toute", "véritable"];

/// Prepositions that never begin a line or a sentence: the command words
/// before them are a noun, "a question mark over the launch".
const EN_CONTINUATIONS: &[&str] = &["of", "over", "about", "than"];
const FR_CONTINUATIONS: &[&str] = &["de", "du", "sur"];

/// A spoken command is never part of a noun phrase: "a new line of
/// products", "a whole new line of shoes", "a big question mark over the
/// launch", "la virgule", "a full stop" keep their words. Punctuation
/// between the words ends the phrase: "item one, new line" is a command.
/// `len` is the number of words of the command at `index`.
fn inside_noun_phrase(words: &Words, index: usize, len: usize, language: PassLanguage) -> bool {
    after_opener(words, index, language) || before_continuation(words, index + len, language)
}

/// The command at `index` follows a determiner or an intensifier.
fn after_opener(words: &Words, index: usize, language: PassLanguage) -> bool {
    let (determiners, intensifiers) = match language {
        PassLanguage::En => (EN_DETERMINERS, EN_INTENSIFIERS),
        PassLanguage::Fr(_) => (FR_DETERMINERS, FR_INTENSIFIERS),
    };
    only_spaces(words, index)
        && index
            .checked_sub(1)
            .and_then(|previous| words.key(previous))
            .is_some_and(|word| {
                determiners.contains(&word.as_str()) || intensifiers.contains(&word.as_str())
            })
}

/// The word at `next`, right after a command, is a lowercase continuation.
/// The comma does not use it: "yes comma of course" is a comma, and the
/// determiner rule already protects "the comma of the list".
fn before_continuation(words: &Words, next: usize, language: PassLanguage) -> bool {
    let continuations = match language {
        PassLanguage::En => EN_CONTINUATIONS,
        PassLanguage::Fr(_) => FR_CONTINUATIONS,
    };
    next < words.items.len()
        && only_spaces(words, next)
        && !words.items[next]
            .word
            .chars()
            .next()
            .is_some_and(char::is_uppercase)
        && words
            .key(next)
            .is_some_and(|word| continuations.contains(&word.as_str()))
}

fn only_spaces(words: &Words, at: usize) -> bool {
    words.items[at].gap.chars().all(|c| c == ' ')
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod typography_tests;
