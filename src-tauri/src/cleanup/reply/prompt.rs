//! Reply validation for the `Prompt` dictation style.
//!
//! A prompt rewrite must:
//! 1. Contain the four required sections in order (`Goal`, `Constraints`,
//!    `Done when`, `Open questions`), with no preamble, no extra headings, and
//!    a non-empty `Goal`.
//! 2. Add no code, file paths, or links/URLs that the speaker did not say.
//! 3. Stay grounded in what the speaker said (allowing clause reordering across
//!    sections and empty-section `None` markers, while rejecting invented
//!    requirements, constraints, criteria, or questions).

use super::{
    is_thai, unit_weight, units, weight, without_apostrophes, without_fillers, without_terms, GAP,
    MIN_KEPT_TENTHS,
};
use crate::cleanup::PromptContext;
use std::collections::HashMap;

const SECTIONS: [&str; 4] = ["goal", "constraints", "done when", "open questions"];

/// Small phrasing adjustments when turning spoken clauses into bullets (e.g.
/// verb infinitives or "do not") get a modest allowance on top of grounded
/// words, while invented sentences or bullets exceed it.
const PROMPT_NEW_SLACK: u32 = 8;
const PROMPT_NEW_SHARE: u32 = 6;

const URL_SCHEMES: [&str; 8] = [
    "http://", "https://", "ftp://", "mailto:", "file://", "ws://", "wss://", "ssh://",
];

const CODE_TOKENS: [&str; 9] = ["=>", "->", "::", "&&", "||", "!=", "==", "{", "}"];

const CODE_LINE_KEYWORDS: [&str; 11] = [
    "fn ",
    "pub ",
    "let ",
    "const ",
    "var ",
    "def ",
    "class ",
    "import ",
    "return ",
    "function ",
    "async ",
];

const COMMON_TLDS: [&str; 31] = [
    "com", "org", "net", "io", "dev", "ai", "app", "co", "edu", "gov", "gg", "me", "sh", "rs",
    "fr", "de", "uk", "eu", "ca", "jp", "cn", "au", "nl", "ch", "xyz", "tech", "cloud", "site",
    "page", "info", "biz",
];

const COMMON_PATH_ROOTS: [&str; 39] = [
    "src",
    "lib",
    "bin",
    "cmd",
    "pkg",
    "app",
    "apps",
    "packages",
    "tests",
    "test",
    "spec",
    "docs",
    "doc",
    "scripts",
    "config",
    "public",
    "assets",
    "components",
    "pages",
    "api",
    "server",
    "client",
    "web",
    "ui",
    "core",
    "utils",
    "helpers",
    "models",
    "views",
    "routes",
    "migrations",
    "fixtures",
    "target",
    "dist",
    "build",
    "etc",
    "usr",
    "var",
    "tmp",
];

const FILE_EXTENSIONS: [&str; 76] = [
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "rb", "java", "kt", "swift", "c",
    "h", "cpp", "hpp", "cc", "cs", "php", "sh", "bash", "zsh", "ps1", "bat", "cmd", "sql", "json",
    "jsonc", "yaml", "yml", "toml", "xml", "html", "htm", "css", "scss", "sass", "less", "md",
    "mdx", "txt", "csv", "tsv", "env", "lock", "cfg", "ini", "conf", "log", "diff", "patch",
    "wasm", "onnx", "gguf", "wav", "mp3", "m4a", "flac", "png", "jpg", "jpeg", "gif", "webp",
    "svg", "ico", "pdf", "exe", "dmg", "msi", "plist", "gradle", "tf", "proto", "graphql", "vue",
];

const DOTFILE_PREFIXES: [&str; 12] = [
    ".env",
    ".git",
    ".eslint",
    ".prettier",
    ".npm",
    ".cargo",
    ".editorconfig",
    ".dockerignore",
    ".nvmrc",
    ".zshrc",
    ".bashrc",
    ".profile",
];

pub(super) fn accept_prompt(dictation: &str, reply: &str, context: &PromptContext) -> bool {
    let Some(sections) = parse_sections(reply) else {
        return false;
    };
    if has_added_code(dictation, reply)
        || has_added_links(dictation, reply)
        || has_added_paths(dictation, reply)
    {
        return false;
    }
    let body = sections
        .iter()
        .enumerate()
        .filter(|(idx, content)| *idx == 0 || !is_empty_or_none(content))
        .map(|(_, content)| content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    is_grounded(dictation, &body, context)
}

/// Extracts the four section bodies in exact order. Rejects any preamble
/// before `Goal`, missing or duplicate sections, extra Markdown headings, or
/// an empty/`None` `Goal`.
fn parse_sections(reply: &str) -> Option<[String; 4]> {
    let mut sections: [Vec<&str>; 4] = Default::default();
    let mut current: Option<usize> = None;

    for line in reply.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            let heading = normalize_heading(trimmed);
            let expected = current.map_or(0, |index| index + 1);
            if expected < SECTIONS.len() && heading == SECTIONS[expected] {
                current = Some(expected);
                continue;
            }
            return None;
        }
        if let Some(heading) = plain_section_heading(trimmed) {
            let expected = current.map_or(0, |index| index + 1);
            if expected < SECTIONS.len() && heading == SECTIONS[expected] {
                current = Some(expected);
                continue;
            }
            return None;
        }
        if let Some(index) = current {
            if !trimmed.is_empty() {
                sections[index].push(trimmed);
            }
        } else if !trimmed.is_empty() {
            return None;
        }
    }

    if current != Some(SECTIONS.len() - 1) {
        return None;
    }
    let joined = sections.map(|lines| lines.join("\n"));
    if is_empty_or_none(&joined[0]) {
        return None;
    }
    Some(joined)
}

fn normalize_heading(line: &str) -> String {
    line.trim_start_matches('#')
        .trim()
        .trim_matches('*')
        .trim()
        .trim_end_matches(':')
        .trim()
        .to_lowercase()
}

fn plain_section_heading(trimmed: &str) -> Option<String> {
    let stripped = trimmed.trim_matches('*').trim();
    let without_colon = stripped.strip_suffix(':')?;
    let normalized = without_colon.trim().to_lowercase();
    SECTIONS
        .contains(&normalized.as_str())
        .then_some(normalized)
}

fn is_empty_or_none(section: &str) -> bool {
    section.lines().all(|line| {
        let cleaned = line
            .trim()
            .trim_start_matches(['-', '*', '•'])
            .trim()
            .trim_end_matches('.')
            .trim()
            .to_lowercase();
        cleaned.is_empty() || cleaned == "none" || cleaned == "n/a"
    })
}

fn has_added_code(dictation: &str, reply: &str) -> bool {
    if (reply.contains("```") && !dictation.contains("```"))
        || (reply.contains("~~~") && !dictation.contains("~~~"))
    {
        return true;
    }
    let dictation_lower = dictation.to_lowercase();

    // Inline backtick spans must appear verbatim (case-insensitively) in the dictation.
    let mut parts = reply.split('`');
    let _first = parts.next();
    let mut inside = true;
    let mut has_unclosed = false;
    for part in parts {
        if inside {
            let inner = part.trim();
            if inner.is_empty() || !dictation_lower.contains(&inner.to_lowercase()) {
                return true;
            }
            has_unclosed = true;
        } else {
            has_unclosed = false;
        }
        inside = !inside;
    }
    if has_unclosed && !dictation.contains('`') {
        return true;
    }

    // Code operators and braces outside backticks.
    if CODE_TOKENS
        .iter()
        .any(|token| reply.contains(token) && !dictation.contains(token))
    {
        return true;
    }

    // Function-call syntax: `ident(` with no space before `(`.
    if has_added_call_syntax(&dictation_lower, reply) {
        return true;
    }

    // CLI flags like `--locked`.
    for raw_token in reply.split_whitespace() {
        let token = raw_token.trim_start_matches(['(', '[', '"', '\'', '`']);
        if let Some(rest) = token.strip_prefix("--") {
            if rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                let flag: String = token
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                if !dictation_lower.contains(&flag.to_lowercase()) {
                    return true;
                }
            }
        }
    }

    // Snake-case identifiers like `auth_middleware`.
    for token in reply.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if let Some((left, right)) = token.split_once('_') {
            if !left.is_empty()
                && !right.is_empty()
                && right.chars().any(|c| c.is_ascii_alphanumeric())
                && !dictation_lower.contains(&token.to_lowercase())
            {
                return true;
            }
        }
    }

    // Indented code lines (4+ leading spaces starting with a code keyword).
    for line in reply.lines() {
        if line.starts_with("    ") || line.starts_with('\t') {
            let trimmed = line.trim();
            let lower = trimmed.to_lowercase();
            if CODE_LINE_KEYWORDS
                .iter()
                .any(|keyword| lower.starts_with(keyword))
                && !dictation_lower.contains(&lower)
            {
                return true;
            }
        }
    }

    false
}

fn has_added_call_syntax(dictation_lower: &str, reply: &str) -> bool {
    let bytes = reply.as_bytes();
    for (index, &byte) in bytes.iter().enumerate() {
        if byte != b'(' || index == 0 {
            continue;
        }
        let prev = bytes[index - 1];
        if !(prev.is_ascii_alphanumeric() || prev == b'_') {
            continue;
        }
        let mut start = index;
        while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
            start -= 1;
        }
        let ident = &reply[start..index];
        if !ident
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        {
            continue;
        }
        let call = format!("{}({})", ident.to_lowercase(), "");
        if !dictation_lower.contains(&call[..call.len() - 1]) {
            return true;
        }
    }
    false
}

fn has_added_links(dictation: &str, reply: &str) -> bool {
    let dictation_lower = dictation.to_lowercase();

    // Markdown links: `[label](target)`.
    let mut rest = reply;
    while let Some(pos) = rest.find("](") {
        let after = &rest[pos + 2..];
        if let Some(end) = after.find([')', '\n']) {
            if after.as_bytes()[end] == b')' {
                let target = after[..end].trim();
                if !target.is_empty() && !dictation_lower.contains(&target.to_lowercase()) {
                    return true;
                }
            }
            rest = &after[end + 1..];
        } else {
            break;
        }
    }

    for raw_token in reply.split_whitespace() {
        let token = trim_link_token(raw_token);
        if token.is_empty() {
            continue;
        }
        let lower = token.to_lowercase();
        let is_scheme = URL_SCHEMES.iter().any(|scheme| lower.starts_with(scheme));
        let is_www = lower.starts_with("www.") && lower[4..].contains('.');
        let is_email = is_email_address(&lower);
        let is_domain = is_bare_domain_token(&lower);
        if (is_scheme || is_www || is_email || is_domain) && !dictation_lower.contains(&lower) {
            return true;
        }
    }

    false
}

fn trim_link_token(raw: &str) -> &str {
    raw.trim_matches(|c: char| {
        matches!(
            c,
            '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | '`' | ',' | ';' | '!' | '?'
        )
    })
    .trim_end_matches(['.', ':'])
}

fn is_email_address(token: &str) -> bool {
    let Some((local, domain)) = token.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !local.contains('@')
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
        && is_domain_labels(domain)
}

fn is_bare_domain_token(token: &str) -> bool {
    let host = token.split('/').next().unwrap_or("");
    let host = host.split(['?', '#']).next().unwrap_or("");
    if !is_domain_labels(host) {
        return false;
    }
    let Some((_, tld)) = host.rsplit_once('.') else {
        return false;
    };
    COMMON_TLDS.contains(&tld)
}

fn is_domain_labels(host: &str) -> bool {
    if !host.contains('.') {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let has_alpha_host = labels[..labels.len() - 1]
        .iter()
        .any(|label| label.bytes().any(|b| b.is_ascii_alphabetic()));
    has_alpha_host
        && labels.iter().all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn has_added_paths(dictation: &str, reply: &str) -> bool {
    let dictation_lower = dictation.to_lowercase();
    let dictation_words = ascii_word_sequence(&dictation_lower);

    for raw_token in reply.split_whitespace() {
        let token = trim_path_token(raw_token);
        if token.is_empty() {
            continue;
        }
        let lower = token.to_lowercase();
        if URL_SCHEMES.iter().any(|scheme| lower.starts_with(scheme)) {
            continue;
        }
        if is_explicit_unix_path(&lower)
            || is_windows_path(&lower)
            || is_slash_path(&lower)
            || is_known_dotfile(&lower)
        {
            let spoken_dotfile = lower
                .strip_prefix('.')
                .is_some_and(|rest| dictation_lower.contains(&format!("dot {rest}")));
            if !dictation_lower.contains(&lower) && !spoken_dotfile {
                return true;
            }
            continue;
        }
        if is_standalone_filename(&lower)
            && !dictation_lower.contains(&lower)
            && !spoken_filename_in_words(&lower, &dictation_words)
        {
            return true;
        }
    }

    false
}

fn trim_path_token(raw: &str) -> &str {
    raw.trim_matches(|c: char| {
        matches!(
            c,
            '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | '`' | ',' | ';' | '!' | '?'
        )
    })
    .trim_end_matches(['.', ':'])
}

fn is_explicit_unix_path(token: &str) -> bool {
    let rest = if let Some(rest) = token.strip_prefix("./") {
        rest
    } else if let Some(rest) = token.strip_prefix("../") {
        rest
    } else if let Some(rest) = token.strip_prefix("~/") {
        rest
    } else if let Some(rest) = token.strip_prefix('/') {
        rest
    } else {
        return false;
    };
    !rest.is_empty()
        && rest
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
        && rest.bytes().all(is_path_byte)
}

fn is_windows_path(token: &str) -> bool {
    let bytes = token.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        return true;
    }
    if let Some((left, right)) = token.split_once('\\') {
        return !left.is_empty()
            && !right.is_empty()
            && left.bytes().all(is_path_byte)
            && right.bytes().all(|b| is_path_byte(b) || b == b'\\');
    }
    false
}

fn is_slash_path(token: &str) -> bool {
    if !token.contains('/') || token.starts_with('/') || token.ends_with('/') {
        return false;
    }
    let segments: Vec<&str> = token.split('/').collect();
    if segments.len() < 2
        || segments
            .iter()
            .any(|seg| seg.is_empty() || !seg.bytes().all(is_path_byte))
    {
        return false;
    }
    // Dates (`12/05/2026`) and ratios (`24/7`) are all digits.
    if segments
        .iter()
        .all(|seg| seg.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    if segments.len() >= 3 {
        return true;
    }
    if segments.iter().any(|seg| seg.starts_with('.')) {
        return true;
    }
    if segments
        .last()
        .is_some_and(|last| is_standalone_filename(last))
    {
        return true;
    }
    if segments
        .first()
        .is_some_and(|first| COMMON_PATH_ROOTS.contains(first))
    {
        return true;
    }
    segments.iter().any(|seg| seg.contains('_'))
}

fn is_known_dotfile(token: &str) -> bool {
    if !token.starts_with('.') || token.starts_with("..") || token.contains('/') {
        return false;
    }
    DOTFILE_PREFIXES
        .iter()
        .any(|prefix| token.starts_with(prefix))
}

fn is_standalone_filename(token: &str) -> bool {
    if token.contains('/') || token.contains('\\') || token.starts_with('.') {
        return false;
    }
    let Some((stem, ext)) = token.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && stem.bytes().any(|b| b.is_ascii_alphabetic())
        && stem.bytes().all(is_path_byte)
        && FILE_EXTENSIONS.contains(&ext)
}

fn is_path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b'~')
}

fn ascii_word_sequence(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect()
}

fn spoken_filename_in_words(filename: &str, dictation_words: &[&str]) -> bool {
    let parts = ascii_word_sequence(filename);
    if parts.len() < 2 {
        return false;
    }
    dictation_words.windows(parts.len()).any(|win| win == parts)
}

/// Checks that the section bodies are grounded in the dictation (order-
/// independent across sections) and neither drop most of what was said nor
/// invent extra requirements, constraints, criteria, or questions.
fn is_grounded(dictation: &str, body: &str, context: &PromptContext) -> bool {
    let spoken_no_fillers_weight = weight(&units(&without_fillers(dictation)));
    let body_raw_units = units(body);
    let body_weight = weight(&body_raw_units);
    if body_weight == 0 || body_weight * 10 < spoken_no_fillers_weight * MIN_KEPT_TENTHS {
        return false;
    }
    if body_weight > spoken_no_fillers_weight * 3 / 2 + 30 {
        return false;
    }

    let terms: Vec<Vec<char>> = context
        .vocabulary
        .iter()
        .chain(&context.names)
        .map(|term| units(term))
        .collect();
    let body_after_terms = without_terms(body_raw_units, &terms);
    let blanked_weight = body_weight.saturating_sub(weight(&body_after_terms));

    let spoken = without_apostrophes(units(dictation));
    let body_units = without_apostrophes(body_after_terms);

    let (spoken_words, mut spoken_unspaced) = split_units(&spoken);
    let (body_words, body_unspaced) = split_units(&body_units);

    let mut matched = blanked_weight;
    let mut added = 0_u32;

    for word in &body_words {
        let word_weight = weight(word);
        if word_grounded(word, &spoken_words) {
            matched += word_weight;
        } else {
            added += word_weight;
        }
    }

    for (ch, count) in body_unspaced {
        let w = unit_weight(ch);
        let available = spoken_unspaced.entry(ch).or_insert(0);
        let kept = count.min(*available);
        *available -= kept;
        matched += kept * w;
        added += (count - kept) * w;
    }

    added <= PROMPT_NEW_SLACK + body_weight / PROMPT_NEW_SHARE
        && matched * 10 >= spoken_no_fillers_weight * MIN_KEPT_TENTHS
}

/// Splits `units` into spaced words (Latin, Cyrillic, digits, etc.) and a
/// frequency table of unspaced characters (Han, kana, Hangul, Thai).
fn split_units(units: &[char]) -> (Vec<Vec<char>>, HashMap<char, u32>) {
    let mut words = Vec::new();
    let mut unspaced = HashMap::new();
    let mut current = Vec::new();

    for &c in units {
        if c == GAP {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        } else if unit_weight(c) >= 2 || is_thai(c) {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            *unspaced.entry(c).or_insert(0) += 1;
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    (words, unspaced)
}

/// Exact match, or a close morphological inflection (e.g. "ajoute"/"ajouter",
/// "persists"/"persist", "passing"/"pass").
fn word_grounded(word: &[char], spoken_words: &[Vec<char>]) -> bool {
    spoken_words.iter().any(|spoken| {
        if word == spoken.as_slice() {
            return true;
        }
        let min_len = word.len().min(spoken.len());
        let max_len = word.len().max(spoken.len());
        if min_len < 4 || max_len - min_len > 4 {
            return false;
        }
        let shared_prefix = word
            .iter()
            .zip(spoken.iter())
            .take_while(|(a, b)| a == b)
            .count();
        shared_prefix >= 4 && shared_prefix + 2 >= min_len && max_len <= shared_prefix + 4
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleanup::reply::accept_output;
    use crate::settings::DictationStyle;

    fn prompt_ctx() -> PromptContext {
        PromptContext {
            style: DictationStyle::Prompt,
            ..PromptContext::default()
        }
    }

    #[test]
    fn accepts_reordered_four_section_prompt_with_nothing_invented() {
        let dictation = "um before anything else don't touch the database schema I want to add a retry button to the upload modal and we're done when the upload tests pass oh and should we keep the old icon";
        let reply = "\
## Goal
Add a retry button to the upload modal.

## Constraints
- Don't touch the database schema.

## Done when
- The upload tests pass.

## Open questions
- Should we keep the old icon?";
        assert_eq!(
            accept_output(dictation, reply, &prompt_ctx()).as_deref(),
            Some(reply)
        );
    }

    #[test]
    fn accepts_none_placeholder_for_unmentioned_sections() {
        let dictation = "Refactor the authentication middleware so expired tokens return 401 instead of 500, don't change the public API, and we're done when the existing auth tests pass.";
        let reply = "\
## Goal
Refactor the authentication middleware so expired tokens return 401 instead of 500.

## Constraints
- Don't change the public API.

## Done when
- The existing auth tests pass.

## Open questions
- None";
        assert_eq!(
            accept_output(dictation, reply, &prompt_ctx()).as_deref(),
            Some(reply)
        );
    }

    #[test]
    fn accepts_french_prompt_with_small_inflection_edits() {
        let dictation = "euh je veux qu'on ajoute un bouton d'export en CSV dans les paramètres sans toucher au format existant et on aura fini quand les tests passent";
        let reply = "\
## Goal
Ajouter un bouton d'export en CSV dans les paramètres.

## Constraints
- Ne pas toucher au format existant.

## Done when
- Les tests passent.

## Open questions
- None";
        assert_eq!(
            accept_output(dictation, reply, &prompt_ctx()).as_deref(),
            Some(reply)
        );
    }

    #[test]
    fn accepts_code_path_and_link_when_the_user_actually_said_them() {
        let dictation = "Update src/cleanup/reply.rs so accept_output checks https://example.com links and keep all existing tests passing.";
        let reply = "\
## Goal
Update src/cleanup/reply.rs so `accept_output` checks https://example.com links.

## Constraints
- None

## Done when
- All existing tests pass.

## Open questions
- None";
        assert_eq!(
            accept_output(dictation, reply, &prompt_ctx()).as_deref(),
            Some(reply)
        );
    }

    #[test]
    fn allows_prose_slashes_and_dates() {
        let dictation = "Support light/dark mode and yes/no prompts for the 24/7 dashboard before 12/05/2026 and make sure tests pass.";
        let reply = "\
## Goal
Support light/dark mode and yes/no prompts for the 24/7 dashboard before 12/05/2026.

## Constraints
- None

## Done when
- Tests pass.

## Open questions
- None";
        assert_eq!(
            accept_output(dictation, reply, &prompt_ctx()).as_deref(),
            Some(reply)
        );
    }

    #[test]
    fn rejects_added_code_blocks_inline_code_calls_flags_and_identifiers() {
        let dictation = "Refactor the authentication middleware so expired tokens return 401 instead of 500 and we're done when the tests pass.";
        let cases = [
            // Fenced code block
            "## Goal\nRefactor the authentication middleware.\n\n```rust\nreturn 401;\n```\n\n## Constraints\n- None\n\n## Done when\n- The tests pass.\n\n## Open questions\n- None",
            // Inline code command not spoken
            "## Goal\nRefactor the authentication middleware so expired tokens return 401 instead of 500.\n\n## Constraints\n- None\n\n## Done when\n- `cargo test` passes.\n\n## Open questions\n- None",
            // Unspoken snake_case identifier
            "## Goal\nRefactor auth_middleware so expired tokens return 401 instead of 500.\n\n## Constraints\n- None\n\n## Done when\n- The tests pass.\n\n## Open questions\n- None",
            // Unspoken function call
            "## Goal\nRefactor validateToken() so expired tokens return 401 instead of 500.\n\n## Constraints\n- None\n\n## Done when\n- The tests pass.\n\n## Open questions\n- None",
            // Unspoken CLI flag
            "## Goal\nRefactor the authentication middleware so expired tokens return 401 instead of 500.\n\n## Constraints\n- None\n\n## Done when\n- Tests pass with --locked.\n\n## Open questions\n- None",
        ];
        for reply in cases {
            assert_eq!(
                accept_output(dictation, reply, &prompt_ctx()),
                None,
                "should reject added code:\n{reply}"
            );
        }
    }

    #[test]
    fn rejects_added_paths_and_filenames() {
        let dictation = "Refactor the authentication middleware so expired tokens return 401 instead of 500 and keep the settings file backwards compatible.";
        let cases = [
            // Slash path
            "## Goal\nRefactor src/middleware/auth.ts so expired tokens return 401 instead of 500.\n\n## Constraints\n- Keep the settings file backwards compatible.\n\n## Done when\n- None\n\n## Open questions\n- None",
            // Root-dir slash path without extension
            "## Goal\nRefactor src/auth so expired tokens return 401 instead of 500.\n\n## Constraints\n- Keep the settings file backwards compatible.\n\n## Done when\n- None\n\n## Open questions\n- None",
            // Standalone filename with extension
            "## Goal\nRefactor the authentication middleware so expired tokens return 401 instead of 500.\n\n## Constraints\n- Keep settings.json backwards compatible.\n\n## Done when\n- None\n\n## Open questions\n- None",
            // Relative path
            "## Goal\nRefactor ./auth so expired tokens return 401 instead of 500.\n\n## Constraints\n- Keep the settings file backwards compatible.\n\n## Done when\n- None\n\n## Open questions\n- None",
            // Windows path
            "## Goal\nRefactor src\\auth.rs so expired tokens return 401 instead of 500.\n\n## Constraints\n- Keep the settings file backwards compatible.\n\n## Done when\n- None\n\n## Open questions\n- None",
            // Dotfile
            "## Goal\nRefactor the authentication middleware so expired tokens return 401 instead of 500.\n\n## Constraints\n- Keep .env backwards compatible.\n\n## Done when\n- None\n\n## Open questions\n- None",
        ];
        for reply in cases {
            assert_eq!(
                accept_output(dictation, reply, &prompt_ctx()),
                None,
                "should reject added path:\n{reply}"
            );
        }
    }

    #[test]
    fn rejects_added_links_urls_and_emails() {
        let dictation = "Update the OAuth login flow to follow the official spec and make sure refresh tokens still work after expiry.";
        let cases = [
            // Markdown link
            "## Goal\nUpdate the OAuth login flow to follow the [official spec](https://oauth.net/2/).\n\n## Constraints\n- Refresh tokens still work after expiry.\n\n## Done when\n- None\n\n## Open questions\n- None",
            // Bare https URL
            "## Goal\nUpdate the OAuth login flow to follow https://oauth.net/2/.\n\n## Constraints\n- Refresh tokens still work after expiry.\n\n## Done when\n- None\n\n## Open questions\n- None",
            // Bare domain
            "## Goal\nUpdate the OAuth login flow to follow oauth.net/2/.\n\n## Constraints\n- Refresh tokens still work after expiry.\n\n## Done when\n- None\n\n## Open questions\n- None",
            // Email address
            "## Goal\nUpdate the OAuth login flow and notify contact@example.com.\n\n## Constraints\n- Refresh tokens still work after expiry.\n\n## Done when\n- None\n\n## Open questions\n- None",
        ];
        for reply in cases {
            assert_eq!(
                accept_output(dictation, reply, &prompt_ctx()),
                None,
                "should reject added link:\n{reply}"
            );
        }
    }

    #[test]
    fn rejects_invented_prose_requirements_or_questions() {
        let dictation = "Add a dark mode toggle to the settings page and make sure the preference persists across restarts.";
        let reply = "\
## Goal
Add a dark mode toggle to the settings page and persist the preference across restarts.

## Constraints
- Follow accessibility contrast guidelines.

## Done when
- Preference persists across restarts.

## Open questions
- Should the default follow the system theme?";
        assert_eq!(accept_output(dictation, reply, &prompt_ctx()), None);
    }

    #[test]
    fn rejects_missing_reordered_extra_sections_or_preamble() {
        let dictation =
            "Add a retry button to the upload modal and make sure all existing upload tests pass.";
        let cases = [
            // Missing Open questions
            "## Goal\nAdd a retry button to the upload modal.\n\n## Constraints\n- None\n\n## Done when\n- All existing upload tests pass.",
            // Preamble before Goal
            "Here is your prompt:\n\n## Goal\nAdd a retry button to the upload modal.\n\n## Constraints\n- None\n\n## Done when\n- All existing upload tests pass.\n\n## Open questions\n- None",
            // Extra section
            "## Goal\nAdd a retry button to the upload modal.\n\n## Constraints\n- None\n\n## Done when\n- All existing upload tests pass.\n\n## Open questions\n- None\n\n## Notes\n- Extra",
            // Wrong order
            "## Constraints\n- None\n\n## Goal\nAdd a retry button to the upload modal.\n\n## Done when\n- All existing upload tests pass.\n\n## Open questions\n- None",
            // Empty Goal
            "## Goal\n- None\n\n## Constraints\n- Add a retry button to the upload modal.\n\n## Done when\n- All existing upload tests pass.\n\n## Open questions\n- None",
        ];
        for reply in cases {
            assert_eq!(
                accept_output(dictation, reply, &prompt_ctx()),
                None,
                "should reject malformed structure:\n{reply}"
            );
        }
    }

    #[test]
    fn accepts_cjk_prompt_when_grounded_and_rejects_invented_cjk() {
        let dictation = "帮我重构认证中间件让过期的令牌返回401不要修改公共接口测试通过就算完成";
        let valid = "\
## Goal
重构认证中间件，让过期的令牌返回401。

## Constraints
- 不要修改公共接口。

## Done when
- 测试通过。

## Open questions
- None";
        assert_eq!(
            accept_output(dictation, valid, &prompt_ctx()).as_deref(),
            Some(valid)
        );

        let invented = "\
## Goal
重构认证中间件，让过期的令牌返回401。

## Constraints
- 不要修改公共接口。
- 必须添加详细性能监控日志和文档说明。

## Done when
- 测试通过。

## Open questions
- 是否需要兼容旧版移动端客户端？";
        assert_eq!(accept_output(dictation, invented, &prompt_ctx()), None);
    }
}
