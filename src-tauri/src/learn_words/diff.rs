//! Pure word-level diffing between what Murmur pasted and what the user edited.
//! Only word-level replacements are extracted; sentences and large rewrites
//! (> 60 % of the text) are ignored.

use crate::audio_toolkit::text::{is_everyday_word, split_elision};
use crate::insights::stats::is_cjk;
use crate::settings::MAX_CUSTOM_WORD_CHARS;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Above this many words the diff is skipped: the alignment is quadratic and
/// nobody retypes a misheard term inside a pasted essay.
const MAX_WORDS: usize = 400;
/// Changing more than 60 % of the pasted words is a rewrite, not a fix.
const MAX_CHANGED_SHARE: f64 = 0.6;
const MAX_CORRECTIONS_PER_DICTATION: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    /// What Murmur wrote instead (one or two words).
    pub heard_as: String,
    /// The single-word spelling the user wants.
    pub word: String,
}

/// Why a diff produced no candidate. Counts only, so it is safe to log.
#[derive(Debug, PartialEq, Eq)]
pub enum Rejected {
    TooLong { words: usize },
    TooLarge { changed: usize, words: usize },
    NoCandidate { changes: usize },
}

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLong { words } => {
                write!(f, "edit too large (words: {words}, limit: {MAX_WORDS})")
            }
            Self::TooLarge { changed, words } => {
                write!(f, "edit too large (changed words: {changed} of {words})")
            }
            Self::NoCandidate { changes } => {
                write!(f, "no word-level replacement found (changes: {changes})")
            }
        }
    }
}

/// The part of `after` that replaced `inserted` inside `before`, when the
/// surrounding text is untouched. `before` is the field's value right after
/// the paste and must contain `inserted` exactly once: with the same text
/// twice, which one is the paste cannot be told, so nothing is watched.
pub fn edited_span<'a>(before: &str, inserted: &str, after: &'a str) -> Option<&'a str> {
    let inserted = inserted.trim();
    if inserted.is_empty() {
        return None;
    }
    let start = before.find(inserted)?;
    if before.rfind(inserted) != Some(start) {
        return None;
    }
    let prefix = &before[..start];
    let suffix = &before[start + inserted.len()..];
    if after.len() < prefix.len() + suffix.len() {
        return None;
    }
    after.strip_prefix(prefix)?.strip_suffix(suffix)
}

/// Compares what Murmur pasted with what the user left in its place and
/// returns word-level replacements. Emptied spans and rewrites changing over
/// 60 % of the text are rejected.
pub fn extract_corrections(inserted: &str, edited: &str) -> Result<Vec<Correction>, Rejected> {
    // Composed and decomposed spellings ("Café", "Cafe\u{301}") compare equal
    // and the learned word is stored composed.
    let inserted: String = inserted.nfc().collect();
    let edited: String = edited.nfc().collect();
    let old = words(&inserted);
    let new = words(&edited);
    if old.len() > MAX_WORDS || new.len() > MAX_WORDS {
        return Err(Rejected::TooLong {
            words: old.len().max(new.len()),
        });
    }
    if old.is_empty() || new.is_empty() {
        return Err(Rejected::TooLarge {
            changed: old.len(),
            words: old.len(),
        });
    }

    let hunks: Vec<Hunk> = diff(&old, &new)
        .into_iter()
        .filter(|hunk| !is_cosmetic(&old[hunk.old.clone()], &new[hunk.new.clone()]))
        .collect();

    if is_large_rewrite(old.len(), new.len(), &hunks) {
        let changed_old: usize = hunks.iter().map(|h| h.old.len()).sum();
        let changed_new: usize = hunks.iter().map(|h| h.new.len()).sum();
        return Err(Rejected::TooLarge {
            changed: changed_old.max(changed_new),
            words: old.len(),
        });
    }

    let changes = hunks.len();
    let mut corrections: Vec<Correction> = Vec::new();
    for hunk in hunks {
        let replaced = &old[hunk.old.clone()];
        let replacement = &new[hunk.new.clone()];
        if !(1..=2).contains(&replaced.len()) || replacement.len() != 1 {
            continue;
        }
        let replaced_core = replaced
            .iter()
            .map(|w| core(w))
            .collect::<Vec<_>>()
            .join(" ");
        let replacement_core = core(replacement[0]);
        let opens_sentence = hunk.new.start == 0 || ends_sentence(new[hunk.new.start - 1]);
        let (heard_as, word) = without_shared_clitics(&replaced_core, replacement_core);
        let sentence_start = replacement_core.starts_with(word) && opens_sentence;

        if !is_valid_replacement(heard_as, word, sentence_start) {
            continue;
        }
        if corrections.iter().any(|existing| existing.word == word) {
            continue;
        }
        corrections.push(Correction {
            heard_as: heard_as.to_string(),
            word: word.to_string(),
        });
        if corrections.len() == MAX_CORRECTIONS_PER_DICTATION {
            break;
        }
    }

    if corrections.is_empty() {
        return Err(Rejected::NoCandidate { changes });
    }
    Ok(corrections)
}

fn is_large_rewrite(old_len: usize, new_len: usize, hunks: &[Hunk]) -> bool {
    let changed_old: usize = hunks.iter().map(|h| h.old.len()).sum();
    let changed_new: usize = hunks.iter().map(|h| h.new.len()).sum();
    match old_len {
        1 => {
            // A 1-word dictation ("Murmure" -> "Murmur") is allowed only when
            // replaced by a single word, never expanded into a phrase.
            !(hunks.len() <= 1 && changed_old <= 1 && changed_new <= 1)
        }
        2 => {
            // Allow fixing 1 of 2 words (50 %) or joining a split word ("Mur mur" -> "Murmur").
            let single_fix = changed_old <= 1 && changed_new <= 1;
            let split_join = hunks.len() == 1 && hunks[0].old.len() == 2 && hunks[0].new.len() == 1;
            !(single_fix || split_join)
        }
        _ => {
            let max_len = old_len.max(new_len) as f64;
            (changed_old as f64) > (old_len as f64) * MAX_CHANGED_SHARE
                || (changed_new as f64) > max_len * MAX_CHANGED_SHARE
        }
    }
}

fn is_valid_replacement(heard_as: &str, word: &str, sentence_start: bool) -> bool {
    if heard_as.is_empty() || word.is_empty() || heard_as == word {
        return false;
    }
    if word.chars().any(char::is_whitespace) {
        return false;
    }
    if word.chars().count() > MAX_CUSTOM_WORD_CHARS
        || heard_as.chars().count() > MAX_CUSTOM_WORD_CHARS
    {
        return false;
    }
    // Never treat CJK runs (written without spaces) as single custom words;
    // Latin words fixed inside CJK text are already split out by `split_scripts`.
    if word.chars().any(is_cjk) || heard_as.chars().any(is_cjk) {
        return false;
    }
    if !word.chars().any(char::is_alphabetic) {
        return false;
    }
    if only_renumbered(heard_as, word) {
        return false;
    }
    // Lowercase everyday words ("their" -> "there", "les" -> "des") are
    // grammar or wording edits, not custom vocabulary.
    if !word.chars().any(char::is_uppercase) && is_everyday_word(word) {
        return false;
    }
    // Capitalizing the first letter of a sentence ("hello" -> "Hello") is
    // punctuation, not a custom word. Internal casing ("iphone" -> "iPhone")
    // or mid-sentence capitalization ("murmur" -> "Murmur") stays eligible.
    if heard_as.to_lowercase() == word.to_lowercase() && sentence_start && is_simple_titlecase(word)
    {
        return false;
    }
    true
}

fn only_renumbered(a: &str, b: &str) -> bool {
    let has_digit = a.chars().any(|c| c.is_ascii_digit()) && b.chars().any(|c| c.is_ascii_digit());
    if !has_digit {
        return false;
    }
    fn non_digits(s: &str) -> impl Iterator<Item = char> + '_ {
        s.chars()
            .filter(|c| !c.is_ascii_digit())
            .flat_map(char::to_lowercase)
    }
    non_digits(a).eq(non_digits(b))
}

fn is_simple_titlecase(word: &str) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_uppercase() && chars.all(|c| !c.is_uppercase())
}

/// Strips a shared French elision ("d'Murmure" / "d'Murmur") or trailing
/// English possessive ("Murmure's" / "Murmur's") kept on both sides.
fn without_shared_clitics<'a>(heard_as: &'a str, word: &'a str) -> (&'a str, &'a str) {
    let (mut left, mut right) = (heard_as, word);
    if let (Some((l_elision, l_rest)), Some((r_elision, r_rest))) =
        (split_elision(left), split_elision(right))
    {
        if l_elision.to_lowercase() == r_elision.to_lowercase() {
            left = l_rest;
            right = r_rest;
        }
    }
    if let (Some(l_base), Some(r_base)) = (strip_possessive(left), strip_possessive(right)) {
        left = l_base;
        right = r_base;
    }
    (left, right)
}

fn strip_possessive(word: &str) -> Option<&str> {
    word.strip_suffix("'s")
        .or_else(|| word.strip_suffix("’s"))
        .or_else(|| word.strip_suffix("'S"))
        .or_else(|| word.strip_suffix("’S"))
}

/// The words of `text`, split at spaces and where Chinese or Japanese meets
/// other letters or digits: `我们用Murmure` → `我们用`, `Murmure`.
fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().flat_map(split_scripts).collect()
}

fn split_scripts(word: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut script = None;
    for (index, c) in word.char_indices().filter(|(_, c)| c.is_alphanumeric()) {
        let cjk = is_cjk(c);
        if script.is_some_and(|before| before != cjk) {
            pieces.push(&word[start..index]);
            start = index;
        }
        script = Some(cjk);
    }
    pieces.push(&word[start..]);
    pieces
}

/// Whether `text` holds `word` as one of its words, punctuation aside.
pub fn contains_word(text: &str, word: &str) -> bool {
    let text: String = text.nfc().collect();
    let word: String = word.nfc().collect();
    words(&text).into_iter().any(|candidate| {
        let base = core(candidate);
        let without_elision = split_elision(base).map_or(base, |(_, rest)| rest);
        [base, without_elision]
            .into_iter()
            .any(|form| form == word || strip_possessive(form) == Some(word.as_str()))
    })
}

/// The word without the punctuation around it. A combining mark after the
/// last letter (`e` + U+0301) belongs to the word.
fn core(word: &str) -> &str {
    word.trim_start_matches(|c: char| !c.is_alphanumeric())
        .trim_end_matches(|c: char| !c.is_alphanumeric() && !is_combining_mark(c))
}

fn ends_sentence(word: &str) -> bool {
    word.trim_end_matches(['"', '\'', '”', '’', ')', ']', '»'])
        .ends_with(['.', '!', '?', '…'])
}

fn is_cosmetic(old: &[&str], new: &[&str]) -> bool {
    old.len() == new.len() && old.iter().zip(new).all(|(a, b)| core(a) == core(b))
}

#[derive(Debug, PartialEq)]
struct Hunk {
    old: std::ops::Range<usize>,
    new: std::ops::Range<usize>,
}

/// Word-level longest-common-subsequence diff on punctuation-stripped words.
fn diff(old: &[&str], new: &[&str]) -> Vec<Hunk> {
    let (n, m) = (old.len(), new.len());
    let same = |i: usize, j: usize| core(old[i]) == core(new[j]);
    let mut lcs = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if same(i, j) {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut hunks = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut old_start, mut new_start) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && same(i, j) {
            push_hunk(&mut hunks, old_start..i, new_start..j);
            i += 1;
            j += 1;
            old_start = i;
            new_start = j;
        } else if j < m && (i == n || lcs[i][j + 1] >= lcs[i + 1][j]) {
            j += 1;
        } else {
            i += 1;
        }
    }
    push_hunk(&mut hunks, old_start..i, new_start..j);
    hunks
}

fn push_hunk(hunks: &mut Vec<Hunk>, old: std::ops::Range<usize>, new: std::ops::Range<usize>) {
    if !old.is_empty() || !new.is_empty() {
        hunks.push(Hunk { old, new });
    }
}
