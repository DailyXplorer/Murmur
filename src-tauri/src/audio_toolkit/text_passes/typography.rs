use super::FrenchVariant;
use std::ops::Range;

const NNBSP: char = '\u{202f}';
const NBSP: char = '\u{00a0}';

/// Applies French punctuation spacing rules for `variant`:
/// - France / Belgium / unspecified (`Standard`): U+202F before `?`, `!`, `;`
///   and inside `« … »` (leaving existing U+00A0/U+202F untouched); U+00A0
///   before `:`.
/// - Canada (`Canada`): U+00A0 before `:` and U+202F inside `« … »` (leaving
///   existing U+00A0/U+202F untouched); no space before `?`, `!`, `;`.
/// - Switzerland (`Switzerland`): U+202F before `?`, `!`, `;`, `:` and inside
///   `« … »` (leaving existing U+00A0/U+202F untouched).
///
/// Leaves code spans/blocks, URLs, e-mails, file paths, HTML entities, times,
/// ratios, numbers, operators and emoticons untouched, and never doubles a
/// space.
pub(super) fn apply(text: &str, variant: FrenchVariant) -> String {
    if !text.contains(['?', '!', ';', ':', '«', '»']) {
        return text.to_string();
    }

    let protected = protected_spans(text);
    let mut out = String::with_capacity(text.len() + 16);
    let mut next_protected = 0;
    let mut i = 0;

    while i < text.len() {
        while next_protected < protected.len() && protected[next_protected].end <= i {
            next_protected += 1;
        }
        if let Some(span) = protected.get(next_protected) {
            if span.start == i {
                out.push_str(&text[span.clone()]);
                i = span.end;
                next_protected += 1;
                continue;
            }
        }

        let ch = text[i..].chars().next().expect("valid char boundary");
        match ch {
            '«' => {
                out.push('«');
                i += '«'.len_utf8();
                let limit = protected
                    .get(next_protected)
                    .map_or(text.len(), |span| span.start);
                let after_spaces = skip_inline_spaces(text, i, limit);
                let spaces = &text[i..after_spaces];
                let next = text[after_spaces..].chars().next();
                if matches!(next, None | Some('\n' | '\r' | '\t' | '»'))
                    || is_single_nbsp_or_nnbsp(spaces)
                {
                    out.push_str(spaces);
                } else {
                    out.push(NNBSP);
                }
                i = after_spaces;
            }
            '»' => {
                let space_start = trailing_inline_space_start(&out);
                let spaces = &out[space_start..];
                let prev = out[..space_start].chars().next_back();
                if matches!(prev, None | Some('\n' | '\r' | '\t' | '«'))
                    || is_single_nbsp_or_nnbsp(spaces)
                {
                    out.push('»');
                } else {
                    out.truncate(space_start);
                    out.push(NNBSP);
                    out.push('»');
                }
                i += '»'.len_utf8();
            }
            '?' | '!' => {
                let limit = protected
                    .get(next_protected)
                    .map_or(text.len(), |span| span.start);
                let mut run_end = i + 1;
                while run_end < limit && matches!(text.as_bytes()[run_end], b'?' | b'!') {
                    run_end += 1;
                }
                let space_start = trailing_inline_space_start(&out);
                if valid_before_high_punct(&out[..space_start])
                    && valid_after_question_or_bang(&text[run_end..])
                {
                    out.truncate(space_start);
                    if let Some(space) = space_before_high(variant) {
                        out.push(space);
                    }
                }
                out.push_str(&text[i..run_end]);
                i = run_end;
            }
            ';' => {
                let space_start = trailing_inline_space_start(&out);
                if valid_before_high_punct(&out[..space_start])
                    && valid_after_semicolon(&text[i + 1..])
                {
                    out.truncate(space_start);
                    if let Some(space) = space_before_high(variant) {
                        out.push(space);
                    }
                }
                out.push(';');
                i += 1;
            }
            ':' => {
                let space_start = trailing_inline_space_start(&out);
                if valid_before_high_punct(&out[..space_start]) && valid_after_colon(&text[i + 1..])
                {
                    out.truncate(space_start);
                    out.push(space_before_colon(variant));
                }
                out.push(':');
                i += 1;
            }
            _ => {
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    out
}

fn space_before_high(variant: FrenchVariant) -> Option<char> {
    match variant {
        FrenchVariant::Standard | FrenchVariant::Switzerland => Some(NNBSP),
        FrenchVariant::Canada => None,
    }
}

fn space_before_colon(variant: FrenchVariant) -> char {
    match variant {
        FrenchVariant::Standard | FrenchVariant::Canada => NBSP,
        FrenchVariant::Switzerland => NNBSP,
    }
}

fn is_inline_space(c: char) -> bool {
    matches!(c, ' ' | NBSP | NNBSP | '\u{2009}')
}

fn is_single_nbsp_or_nnbsp(spaces: &str) -> bool {
    spaces == "\u{00a0}" || spaces == "\u{202f}"
}

fn skip_inline_spaces(text: &str, from: usize, limit: usize) -> usize {
    let mut pos = from;
    while pos < limit {
        let ch = text[pos..limit].chars().next().expect("valid boundary");
        if !is_inline_space(ch) {
            break;
        }
        pos += ch.len_utf8();
    }
    pos
}

fn trailing_inline_space_start(text: &str) -> usize {
    let mut start = text.len();
    for (idx, ch) in text.char_indices().rev() {
        if is_inline_space(ch) {
            start = idx;
        } else {
            break;
        }
    }
    start
}

fn valid_before_high_punct(before: &str) -> bool {
    let Some(prev) = before.chars().next_back() else {
        return false;
    };
    if prev.is_alphanumeric() {
        return true;
    }
    match prev {
        '»' | '”' | '’' | '"' | '\'' | ']' | '}' | '.' | '…' | '%' | '€' | '$' | '£' | '¥'
        | '°' | '‰' => true,
        // Closing paren only when it closes something, never a reverse emoticon `):`.
        ')' => before[..before.len() - 1]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace()),
        // Closing markdown emphasis or inline code span (`**Note** :`, `` `foo` ? ``),
        // never a bare list bullet (`* :`).
        '`' | '*' | '_' => before[..before.len() - prev.len_utf8()]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace()),
        _ => false,
    }
}

fn valid_after_question_or_bang(after: &str) -> bool {
    let mut chars = after.chars();
    match chars.next() {
        None => true,
        Some(c) if c.is_whitespace() => true,
        Some('»' | '”' | '’' | '"' | '\'' | ')' | ']' | '}' | '…') => true,
        // Ellipsis written with ASCII dots (`Quoi ?...`), never optional chaining (`a?.b`).
        Some('.') => chars.next() == Some('.'),
        // Closing Markdown emphasis (`**Vraiment ?**`), never globs (`file?*.txt`).
        Some(mark @ ('*' | '_')) => after
            .trim_start_matches(mark)
            .chars()
            .next()
            .is_none_or(|c| {
                c.is_whitespace() || matches!(c, '»' | '”' | '’' | '"' | '\'' | ')' | ']' | '}')
            }),
        _ => false,
    }
}

fn valid_after_semicolon(after: &str) -> bool {
    match after.chars().next() {
        None => true,
        Some(c) if c.is_whitespace() => true,
        Some('»' | '”' | '"' | '’') => true,
        _ => false,
    }
}

fn valid_after_colon(after: &str) -> bool {
    match after.chars().next() {
        None => true,
        Some(c) if c.is_whitespace() => true,
        _ => false,
    }
}

/// Non-overlapping byte ranges that must be copied verbatim: fenced code
/// blocks, inline code spans, URLs/URIs, e-mail addresses, file paths, and
/// HTML entities.
fn protected_spans(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;

    while i < text.len() {
        if i == 0 || bytes[i - 1] == b'\n' {
            if let Some(end) = scan_fenced_code(text, i) {
                spans.push(i..end);
                i = end;
                continue;
            }
        }

        if bytes[i] == b'`' {
            let ticks = count_byte(bytes, i, b'`');
            if let Some(end) = scan_inline_code(text, i, ticks) {
                spans.push(i..end);
                i = end;
            } else {
                i += ticks;
            }
            continue;
        }

        if is_token_boundary(text, i) {
            if let Some(end) = scan_url(text, i)
                .or_else(|| scan_email(text, i))
                .or_else(|| scan_path(text, i))
            {
                spans.push(i..end);
                i = end;
                continue;
            }
        }

        if bytes[i] == b'&' {
            if let Some(end) = scan_html_entity(text, i) {
                spans.push(i..end);
                i = end;
                continue;
            }
        }

        i += text[i..].chars().next().expect("valid boundary").len_utf8();
    }

    spans
}

fn count_byte(bytes: &[u8], from: usize, needle: u8) -> usize {
    bytes[from..].iter().take_while(|&&b| b == needle).count()
}

fn is_token_boundary(text: &str, at: usize) -> bool {
    text[..at].chars().next_back().is_none_or(|c| {
        c.is_whitespace() || matches!(c, '(' | '[' | '{' | '<' | '«' | '"' | '\'' | '“' | '‘')
    })
}

fn scan_fenced_code(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let indent = count_byte(bytes, at, b' ');
    if indent > 3 || at + indent >= bytes.len() {
        return None;
    }
    let fence_byte = bytes[at + indent];
    if !matches!(fence_byte, b'`' | b'~') {
        return None;
    }
    let fence_len = count_byte(bytes, at + indent, fence_byte);
    if fence_len < 3 {
        return None;
    }
    let info_start = at + indent + fence_len;
    let first_nl = text[info_start..].find('\n')? + info_start;
    if fence_byte == b'`' && text[info_start..first_nl].contains('`') {
        return None;
    }

    let mut line_start = first_nl + 1;
    while line_start < text.len() {
        let line_end = text[line_start..]
            .find('\n')
            .map_or(text.len(), |offset| line_start + offset);
        let line = text[line_start..line_end].trim_end_matches('\r');
        let trimmed = line.trim_start_matches(' ');
        let leading_spaces = line.len() - trimmed.len();
        if leading_spaces <= 3 {
            let closing = count_byte(trimmed.as_bytes(), 0, fence_byte);
            if closing >= fence_len
                && trimmed[closing..]
                    .bytes()
                    .all(|b| matches!(b, b' ' | b'\t'))
            {
                return Some((line_end + 1).min(text.len()));
            }
        }
        line_start = (line_end + 1).min(text.len());
    }
    None
}

fn scan_inline_code(text: &str, at: usize, ticks: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut pos = at + ticks;
    while pos < bytes.len() {
        if bytes[pos] == b'\n' {
            let next = pos + 1;
            if next < bytes.len()
                && (bytes[next] == b'\n'
                    || (bytes[next] == b'\r' && next + 1 < bytes.len() && bytes[next + 1] == b'\n'))
            {
                return None;
            }
        }
        if bytes[pos] == b'`' {
            let close = count_byte(bytes, pos, b'`');
            if close == ticks {
                return Some(pos + close);
            }
            pos += close;
            continue;
        }
        pos += 1;
    }
    None
}

const COLON_URI_SCHEMES: &[&str] = &[
    "mailto:",
    "tel:",
    "urn:",
    "data:",
    "about:",
    "javascript:",
    "file:",
];

fn scan_url(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at..];
    let has_scheme =
        scan_scheme_prefix(rest) || starts_with_www_url(rest) || starts_with_colon_uri(rest);
    if !has_scheme {
        return None;
    }
    let end = consume_url_token(text, at);
    (end > at).then_some(end)
}

fn scan_scheme_prefix(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    if bytes.first().is_none_or(|b| !b.is_ascii_alphabetic()) {
        return false;
    }
    let len = bytes
        .iter()
        .take(32)
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        .count();
    let after = &rest[len..];
    after
        .strip_prefix("://")
        .and_then(|tail| tail.chars().next())
        .is_some_and(|c| !is_url_stop(c))
}

fn starts_with_www_url(rest: &str) -> bool {
    if rest.len() < 7
        || !rest
            .as_bytes()
            .get(..4)
            .is_some_and(|head| head.eq_ignore_ascii_case(b"www."))
    {
        return false;
    }
    let after = &rest[4..];
    if !after.as_bytes()[0].is_ascii_alphanumeric() {
        return false;
    }
    let token_end = after.find(|c: char| is_url_stop(c)).unwrap_or(after.len());
    after[..token_end].contains('.')
}

fn starts_with_colon_uri(rest: &str) -> bool {
    COLON_URI_SCHEMES.iter().any(|scheme| {
        rest.len() > scheme.len()
            && rest
                .as_bytes()
                .get(..scheme.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(scheme.as_bytes()))
            && rest[scheme.len()..]
                .chars()
                .next()
                .is_some_and(|c| !is_url_stop(c))
    })
}

fn is_url_stop(c: char) -> bool {
    c.is_whitespace() || matches!(c, '<' | '>' | '"' | '«' | '»' | '“' | '”')
}

fn consume_url_token(text: &str, at: usize) -> usize {
    let mut end = at;
    for (offset, ch) in text[at..].char_indices() {
        if is_url_stop(ch) {
            break;
        }
        end = at + offset + ch.len_utf8();
    }
    trim_unbalanced_closers(text, at, end)
}

fn trim_unbalanced_closers(text: &str, start: usize, mut end: usize) -> usize {
    while end > start {
        let slice = &text[start..end];
        let Some(last) = slice.chars().next_back() else {
            break;
        };
        let unbalanced = match last {
            ')' => count_char(slice, ')') > count_char(slice, '('),
            ']' => count_char(slice, ']') > count_char(slice, '['),
            '}' => count_char(slice, '}') > count_char(slice, '{'),
            '\'' => text[..start].ends_with('\''),
            _ => false,
        };
        if unbalanced {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    end
}

fn count_char(text: &str, target: char) -> usize {
    text.chars().filter(|&c| c == target).count()
}

fn scan_email(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut pos = at;
    let mut has_alnum = false;
    while pos < bytes.len() {
        let b = bytes[pos];
        if b.is_ascii_alphanumeric() {
            has_alnum = true;
            pos += 1;
        } else if matches!(b, b'.' | b'_' | b'%' | b'+' | b'-' | b'!' | b'?') {
            pos += 1;
        } else {
            break;
        }
    }
    if !has_alnum || pos >= bytes.len() || bytes[pos] != b'@' {
        return None;
    }
    pos += 1;
    let domain_start = pos;
    while pos < bytes.len() {
        let b = bytes[pos];
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-') {
            pos += 1;
        } else {
            break;
        }
    }
    // Trim trailing dots (sentence full stop after an e-mail).
    while pos > domain_start && bytes[pos - 1] == b'.' {
        pos -= 1;
    }
    let domain = &text[domain_start..pos];
    let last_dot = domain.rfind('.')?;
    let tld = &domain[last_dot + 1..];
    if last_dot == 0
        || tld.len() < 2
        || !tld.bytes().all(|b| b.is_ascii_alphabetic())
        || domain.split('.').any(|label| label.is_empty())
    {
        return None;
    }
    Some(pos)
}

fn scan_path(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at..];
    let bytes = rest.as_bytes();

    // Windows drive path: `C:\...` or `D:/...`.
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        return Some(consume_url_token(text, at));
    }

    // Unix rooted, home, or dot-relative path: `/...`, `~/...`, `./...`, `../...`.
    let unix_prefix = if rest.starts_with("../") {
        Some(3)
    } else if rest.starts_with("~/") || rest.starts_with("./") {
        Some(2)
    } else if rest.starts_with('/') {
        Some(1)
    } else {
        None
    };

    if let Some(prefix_len) = unix_prefix {
        let after = rest.get(prefix_len..)?;
        if !after
            .as_bytes()
            .first()
            .is_some_and(|b| is_path_segment_byte(*b))
        {
            return None;
        }
        let end = trim_path_trailing_punct(text, at, consume_url_token(text, at));
        return (end > at + prefix_len).then_some(end);
    }

    // Multi-segment relative path (`src/main.rs:42`, `docs/guide.md`).
    let first_seg = bytes
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        .count();
    if first_seg == 0 || bytes.get(first_seg) != Some(&b'/') {
        return None;
    }
    if !bytes
        .get(first_seg + 1)
        .is_some_and(|b| is_path_segment_byte(*b))
    {
        return None;
    }
    let end = trim_path_trailing_punct(text, at, consume_url_token(text, at));
    (end > at + first_seg + 1).then_some(end)
}

fn is_path_segment_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'~' | b'+')
}

fn trim_path_trailing_punct(text: &str, start: usize, mut end: usize) -> usize {
    while end > start {
        let last = text.as_bytes()[end - 1];
        if matches!(last, b'?' | b'!' | b';') {
            end -= 1;
        } else if last == b':' && !text[start..end - 1].contains(':') {
            // Keep `src/main.rs:42:` intact, but let `oui/non:` format its colon.
            end -= 1;
        } else {
            break;
        }
    }
    end
}

fn scan_html_entity(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at + 1..];
    let bytes = rest.as_bytes();
    let semi = bytes.iter().take(33).position(|&b| b == b';')?;
    let body = &bytes[..semi];
    let valid = if let Some(digits) = body.strip_prefix(b"#") {
        if let Some(hex) = digits
            .strip_prefix(b"x")
            .or_else(|| digits.strip_prefix(b"X"))
        {
            (1..=6).contains(&hex.len()) && hex.iter().all(u8::is_ascii_hexdigit)
        } else {
            (1..=7).contains(&digits.len()) && digits.iter().all(u8::is_ascii_digit)
        }
    } else {
        (2..=32).contains(&body.len())
            && body[0].is_ascii_alphabetic()
            && body.iter().all(u8::is_ascii_alphanumeric)
    };
    valid.then_some(at + 1 + semi + 1)
}
