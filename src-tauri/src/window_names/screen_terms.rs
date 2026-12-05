//! Extracts uncommon terms visible in the frontmost window for on-device
//! keyword boosting: mixed-case identifiers, underscore identifiers, acronyms,
//! and proper nouns. Runs purely in memory on text already stripped of secure
//! fields; nothing is stored or logged.

use crate::audio_toolkit::text::is_everyday_word;
use crate::field_excerpt::FieldExcerpt;
use std::collections::{HashMap, HashSet};

/// Maximum uncommon terms extracted from one window for keyword boosting.
pub(crate) const MAX_SCREEN_TERMS: usize = 24;

/// Shorter terms cause false replacements in CTC boosting (e.g. "or" -> "VR").
const MIN_TERM_CHARS: usize = 3;
const MAX_TERM_CHARS: usize = 40;
/// Acronyms longer than this are almost always shouted headings or labels.
const MAX_ACRONYM_CHARS: usize = 8;
/// Plain unbroken words this long without humps or underscores are keys/hashes.
const LONG_PLAIN_TOKEN_CHARS: usize = 20;

/// Common all-caps UI, log, and code keywords that are not domain acronyms.
const COMMON_UPPERCASE: &[&str] = &[
    "CANCEL", "CONFIG", "CTRL", "DEBUG", "DEFAULT", "DELETE", "DONE", "EDIT", "ENTER", "ERROR",
    "EXIT", "EXPORT", "FAIL", "FALSE", "FATAL", "FIXME", "IMPORT", "INFO", "NULL", "PASS", "QUIT",
    "SAVE", "SEARCH", "SELECT", "SHIFT", "SKIP", "SPACE", "STATUS", "SUBMIT", "TEST", "TODO",
    "TRACE", "UNKNOWN", "UPDATE", "VIEW", "WARN", "WARNING",
];

/// Priority tier for ranking candidates when a window has more than
/// `MAX_SCREEN_TERMS` terms. Code symbols and mixed-case terms rarely collide
/// with everyday speech and come first; proper nouns fill remaining slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    Symbol = 0,
    Acronym = 1,
    ProperNoun = 2,
}

struct Candidate {
    spelling: String,
    tier: Tier,
    in_excerpt: bool,
    count: usize,
    first_seen: usize,
}

/// Uncommon terms from the focused field excerpt (if read) and the rest of the
/// window, ranked by proximity, specificity, and frequency, capped at
/// `MAX_SCREEN_TERMS`.
pub(super) fn screen_boost_terms_in(
    field: Option<&FieldExcerpt>,
    window_text: &str,
) -> Vec<String> {
    let excerpt = field
        .map(|field| format!("{}\n{}", field.before, field.after))
        .unwrap_or_default();
    extract_ranked(&excerpt, window_text)
}

/// Uncommon terms visible in `text`: mixed-case symbols, underscore
/// identifiers, acronyms, and proper nouns. Capped at `MAX_SCREEN_TERMS`.
#[cfg(test)]
pub fn screen_boost_terms(text: &str) -> Vec<String> {
    extract_ranked("", text)
}

fn extract_ranked(excerpt: &str, window_text: &str) -> Vec<String> {
    let mut lowercase_words = HashSet::new();
    collect_lowercase_words(excerpt, &mut lowercase_words);
    collect_lowercase_words(window_text, &mut lowercase_words);

    let mut entries: HashMap<String, Candidate> = HashMap::new();
    let mut order = 0usize;
    scan_text(excerpt, true, &lowercase_words, &mut entries, &mut order);
    scan_text(
        window_text,
        false,
        &lowercase_words,
        &mut entries,
        &mut order,
    );

    let mut ranked: Vec<Candidate> = entries.into_values().collect();
    ranked.sort_by(|a, b| {
        b.in_excerpt
            .cmp(&a.in_excerpt)
            .then(a.tier.cmp(&b.tier))
            .then(b.count.cmp(&a.count))
            .then(a.first_seen.cmp(&b.first_seen))
    });
    ranked
        .into_iter()
        .take(MAX_SCREEN_TERMS)
        .map(|candidate| candidate.spelling)
        .collect()
}

fn collect_lowercase_words(text: &str, out: &mut HashSet<String>) {
    for chunk in text.split_whitespace() {
        if is_url(chunk) {
            continue;
        }
        for piece in split_code_tokens(chunk) {
            let word = trim_edges(piece);
            if !word.is_empty()
                && !word.contains('_')
                && word.chars().any(char::is_alphabetic)
                && !word.chars().any(char::is_uppercase)
            {
                out.insert(word.to_string());
            }
        }
    }
}

fn scan_text(
    text: &str,
    in_excerpt: bool,
    lowercase_words: &HashSet<String>,
    entries: &mut HashMap<String, Candidate>,
    order: &mut usize,
) {
    for line in text.lines() {
        let mut sentence_start = true;
        for chunk in line.split_whitespace() {
            if is_url(chunk) {
                sentence_start = false;
                continue;
            }
            if let Some(parts) = address_parts(chunk) {
                for part in parts {
                    if let Some(tier) = classify(&part, false, lowercase_words) {
                        record(part, tier, in_excerpt, entries, order);
                    }
                }
                sentence_start = false;
                continue;
            }
            let pieces: Vec<&str> = split_code_tokens(chunk).collect();
            let single_piece = pieces.len() == 1;
            for (index, piece) in pieces.into_iter().enumerate() {
                let word = trim_edges(piece);
                let at_sentence_start = sentence_start && index == 0 && single_piece;
                if let Some(tier) = classify(word, at_sentence_start, lowercase_words) {
                    record(word.to_string(), tier, in_excerpt, entries, order);
                }
            }
            sentence_start = chunk.ends_with(['.', '!', '?', ':', '•', '|']);
        }
    }
}

fn record(
    spelling: String,
    tier: Tier,
    in_excerpt: bool,
    entries: &mut HashMap<String, Candidate>,
    order: &mut usize,
) {
    let key = spelling.to_lowercase();
    *order += 1;
    let seen = *order;
    entries
        .entry(key)
        .and_modify(|candidate| {
            candidate.count += 1;
            candidate.in_excerpt |= in_excerpt;
            if tier < candidate.tier {
                candidate.tier = tier;
                candidate.spelling = spelling.clone();
            }
        })
        .or_insert(Candidate {
            spelling,
            tier,
            in_excerpt,
            count: 1,
            first_seen: seen,
        });
}

fn is_url(chunk: &str) -> bool {
    let lower = chunk.to_ascii_lowercase();
    lower.contains("://") || lower.starts_with("www.")
}

fn split_code_tokens(chunk: &str) -> impl Iterator<Item = &str> {
    chunk
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-' | '\''))
        .filter(|piece| !piece.is_empty())
}

fn trim_edges(piece: &str) -> &str {
    piece.trim_matches(|c: char| !c.is_alphanumeric())
}

/// Extracts `@handle` or the alphabetic name parts of `first.last@example.com`.
fn address_parts(chunk: &str) -> Option<Vec<String>> {
    let token = chunk.trim_matches(|c: char| c.is_ascii_punctuation() && c != '@' && c != '_');
    if let Some(handle) = token.strip_prefix('@') {
        let handle = handle.trim_end_matches(|c: char| !c.is_alphanumeric());
        let valid = handle.chars().count() >= MIN_TERM_CHARS
            && handle.chars().all(|c| c.is_alphanumeric() || c == '_');
        return valid.then(|| vec![handle.to_string()]);
    }
    let (local, domain) = token.split_once('@')?;
    if !domain.contains('.') {
        return None;
    }
    let parts: Vec<String> = local
        .split(['.', '_', '-', '+'])
        .filter(|part| {
            part.chars().count() >= MIN_TERM_CHARS && part.chars().all(char::is_alphabetic)
        })
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| {
                    first
                        .to_uppercase()
                        .chain(chars.flat_map(char::to_lowercase))
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();
    Some(parts)
}

fn classify(word: &str, sentence_start: bool, lowercase_words: &HashSet<String>) -> Option<Tier> {
    let char_count = word.chars().count();
    if !(MIN_TERM_CHARS..=MAX_TERM_CHARS).contains(&char_count) {
        return None;
    }
    if !word
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '\''))
    {
        return None;
    }
    if word.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }

    if is_underscore_identifier(word) {
        return (!looks_like_secret(word, true)).then_some(Tier::Symbol);
    }

    if is_mixed_case(word) {
        return (!looks_like_secret(word, true)).then_some(Tier::Symbol);
    }

    if is_acronym(word, char_count, lowercase_words) {
        return (!looks_like_secret(word, false)).then_some(Tier::Acronym);
    }

    if is_proper_noun(word, sentence_start, lowercase_words) {
        return (!looks_like_secret(word, false)).then_some(Tier::ProperNoun);
    }

    None
}

/// An identifier with an internal underscore joining alphanumeric segments,
/// such as `window_names_enabled` or `MAX_BOOST_TERMS`.
fn is_underscore_identifier(word: &str) -> bool {
    if !word.contains('_') || word.contains('-') || word.contains('\'') {
        return false;
    }
    let mut non_empty = 0usize;
    let mut has_alpha = false;
    for segment in word.split('_') {
        if segment.is_empty() {
            return false;
        }
        non_empty += 1;
        has_alpha |= segment.chars().any(char::is_alphabetic);
    }
    non_empty >= 2 && has_alpha
}

/// A camelCase or PascalCase symbol with at least one lowercase letter and at
/// least one internal uppercase letter, such as `useSettingsStore`, `iPhone`,
/// `macOS`, `SQLite`, or `GraphQL`.
fn is_mixed_case(word: &str) -> bool {
    let has_lowercase = word.chars().any(char::is_lowercase);
    let inner_capital = word.chars().skip(1).any(char::is_uppercase);
    has_lowercase && inner_capital
}

/// A short all-caps acronym (`API`, `HTTP`, `JSON`, `WASM`, `WASAPI`, `UTF8`)
/// that is neither an everyday word nor a common uppercase UI/log label.
fn is_acronym(word: &str, char_count: usize, lowercase_words: &HashSet<String>) -> bool {
    if char_count > MAX_ACRONYM_CHARS {
        return false;
    }
    let Some(first) = word.chars().next() else {
        return false;
    };
    if !first.is_ascii_uppercase() {
        return false;
    }
    let upper_count = word.chars().filter(|c| c.is_ascii_uppercase()).count();
    if upper_count < 2
        || !word
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return false;
    }
    if COMMON_UPPERCASE.contains(&word) {
        return false;
    }
    let lower = word.to_ascii_lowercase();
    !is_everyday_word(&lower) && !lowercase_words.contains(&lower)
}

/// A mid-sentence capitalised proper noun that is neither seen lowercase in the
/// same window nor an everyday English/French word.
fn is_proper_noun(word: &str, sentence_start: bool, lowercase_words: &HashSet<String>) -> bool {
    if sentence_start {
        return false;
    }
    let Some(first) = word.chars().next() else {
        return false;
    };
    if !first.is_uppercase() || !word.chars().any(char::is_lowercase) {
        return false;
    }
    let lower = word.to_lowercase();
    !lowercase_words.contains(&lower) && !is_everyday_word(&lower)
}

/// Rejects generated keys, hashes, base62/base64 strings, and random passwords
/// while keeping real multi-hump identifiers like `useSettingsStore` and
/// `AudioRecordingManager`.
fn looks_like_secret(word: &str, structured_identifier: bool) -> bool {
    let char_count = word.chars().count();
    if !structured_identifier {
        let segments: Vec<&str> = word
            .split(['-', '\''])
            .filter(|segment| !segment.is_empty())
            .collect();
        let hyphenated_words = segments.iter().all(|segment| {
            segment.chars().all(char::is_alphabetic)
                && segment.chars().count() < LONG_PLAIN_TOKEN_CHARS
        });
        if char_count >= LONG_PLAIN_TOKEN_CHARS && !hyphenated_words {
            return true;
        }
    }

    // Hex hashes with at least one digit (`Deadbeef0042`, `Fa3c9e1b7d5a`).
    if word.len() >= 8
        && word.chars().all(|c| c.is_ascii_hexdigit())
        && word.chars().any(|c| c.is_ascii_digit())
    {
        return true;
    }

    // Multiple digit runs or letters continuing after a digit run (`Xk9mPq2vLr7T`,
    // `AKIAIOSFODNN7EXAMPLE`), while allowing `GPT-4o`, `iPhone15`, `WebView2`,
    // `UTF8`, `SHA256`, and `v2_handler`.
    for segment in word.split(['_', '-', '\'']) {
        let mut digit_runs = 0usize;
        let mut letters_after_digits = 0usize;
        let mut previous_digit = false;
        for c in segment.chars().filter(|c| c.is_alphanumeric()) {
            let digit = c.is_numeric();
            if digit && !previous_digit {
                digit_runs += 1;
                letters_after_digits = 0;
            } else if !digit && digit_runs > 0 {
                letters_after_digits += 1;
            }
            previous_digit = digit;
        }
        if digit_runs > 1 || letters_after_digits > 1 {
            return true;
        }
    }

    // Alternating-case gibberish (`hGqWzKpLxV`, `aBcDeFgHiJ`) has many tiny
    // humps; real camelCase identifiers (`useSettingsStore`,
    // `AudioRecordingManager`) have multi-letter words.
    if !word.contains('_') {
        let humps = camel_hump_count(word);
        let letters = word.chars().filter(|c| c.is_alphabetic()).count();
        if humps >= 4 && letters < humps * 3 {
            return true;
        }
    }

    // Consonant soup (`hGqWzKpLxV`, `Xkqzvbnm`) in non-acronym ASCII tokens.
    let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
    let all_upper = letters.iter().all(|c| c.is_uppercase());
    if !all_upper && letters.len() >= 8 && letters.iter().all(char::is_ascii_alphabetic) {
        let vowels = letters
            .iter()
            .filter(|c| "aeiouyAEIOUY".contains(**c))
            .count();
        if vowels * 7 < letters.len() {
            return true;
        }
    }

    false
}

/// Counts case-bounded humps in a camelCase/PascalCase token:
/// `useSettingsStore` -> 3 (`use`, `Settings`, `Store`),
/// `hGqWzKpLxV` -> 6 (`h`, `Gq`, `Wz`, `Kp`, `Lx`, `V`).
fn camel_hump_count(word: &str) -> usize {
    let chars: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
    if chars.is_empty() {
        return 0;
    }
    let mut humps = 1usize;
    for i in 1..chars.len() {
        let prev = chars[i - 1];
        let curr = chars[i];
        let next = chars.get(i + 1).copied();
        let lower_to_upper = prev.is_lowercase() && curr.is_uppercase();
        let acronym_end =
            prev.is_uppercase() && curr.is_uppercase() && next.is_some_and(char::is_lowercase);
        if lower_to_upper || acronym_end {
            humps += 1;
        }
    }
    humps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_camel_case_pascal_case_and_snake_case_from_code() {
        let code = r#"
            import { useSettingsStore } from "@/stores/settingsStore";
            const manager = AudioRecordingManager::try_start_recording(window_names_enabled);
            let limit = MAX_BOOST_TERMS;
        "#;
        let terms = screen_boost_terms(code);
        for expected in [
            "useSettingsStore",
            "settingsStore",
            "AudioRecordingManager",
            "try_start_recording",
            "window_names_enabled",
            "MAX_BOOST_TERMS",
        ] {
            assert!(
                terms.contains(&expected.to_string()),
                "missing {expected} in {terms:?}"
            );
        }
    }

    #[test]
    fn extracts_acronyms_while_skipping_everyday_words_and_ui_labels() {
        let text = "TODO: SAVE the API and HTTP JSON payload to SQLite using WASM or ONNX. \
                    NEW FILE EDIT VIEW ERROR WARN DEBUG INFO.";
        let terms = screen_boost_terms(text);
        for expected in ["SQLite", "API", "HTTP", "JSON", "WASM", "ONNX"] {
            assert!(
                terms.contains(&expected.to_string()),
                "missing {expected} in {terms:?}"
            );
        }
        for skipped in [
            "TODO", "SAVE", "NEW", "FILE", "EDIT", "VIEW", "ERROR", "WARN", "DEBUG", "INFO",
        ] {
            assert!(
                !terms.contains(&skipped.to_string()),
                "should skip {skipped}, got {terms:?}"
            );
        }
    }

    #[test]
    fn extracts_proper_nouns_without_everyday_words_or_sentence_starts() {
        let text = "Shipping soon. Talked to Ingrid and Ghislaine about Kubernetes.\n\
                    Open Table Window for Murmur.";
        let terms = screen_boost_terms(text);
        assert_eq!(terms, vec!["Ingrid", "Ghislaine", "Kubernetes", "Murmur"]);
    }

    #[test]
    fn skips_short_tokens_urls_and_generated_secrets() {
        let text = "visit https://example.com/useSecretToken and www.Example.com \
                    check AI UI OK Xk9mPq2vLr7T Tr0ub4dor&3 hGqWzKpLxV Xkqzvbnm \
                    aB3dE5fG7hJ9kL1mN0pQ Deadbeef0042 Fa3c9e1b7d5a AKIAIOSFODNN7EXAMPLE \
                    and keep useSettingsStore";
        assert_eq!(screen_boost_terms(text), vec!["useSettingsStore"]);
    }

    #[test]
    fn ranks_excerpt_and_symbols_ahead_of_proper_nouns_and_caps_at_24() {
        let mut window = String::new();
        for i in 0..30 {
            window.push_str(&format!("talked with Person{i} today\n"));
        }
        window.push_str("const x = useSettingsStore();\n");
        let excerpt = FieldExcerpt {
            before: "edit boost_terms_for(".to_string(),
            after: ")".to_string(),
        };
        let terms = screen_boost_terms_in(Some(&excerpt), &window);
        assert_eq!(terms.len(), MAX_SCREEN_TERMS);
        assert_eq!(terms[0], "boost_terms_for");
        assert_eq!(terms[1], "useSettingsStore");
    }

    #[test]
    fn deduplicates_case_insensitively() {
        let text = "useSettingsStore and usesettingsstore and useSettingsStore";
        assert_eq!(screen_boost_terms(text), vec!["useSettingsStore"]);
    }
}
