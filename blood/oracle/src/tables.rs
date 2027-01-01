//! Writes the port's generated files. `unicode_data.blood` holds the character
//! properties the text passes read from Rust's standard library and Blood's
//! does not have: they come from the Rust the app is built with, by asking it
//! about every scalar value, so the port answers as the app does.
//! `common_words.blood` holds the app's `common_words.txt`, sorted.

use std::fmt::Write;

const PER_LINE: usize = 12;

fn scalars() -> impl Iterator<Item = char> {
    (0..=u32::from(char::MAX)).filter_map(char::from_u32)
}

fn ranges(name: &str, about: &str, holds: impl Fn(char) -> bool) -> String {
    let mut bounds: Vec<u32> = Vec::new();
    for c in scalars().filter(|c| holds(*c)) {
        match bounds.last_mut() {
            Some(end) if *end == u32::from(c) => *end += 1,
            _ => bounds.extend([u32::from(c), u32::from(c) + 1]),
        }
    }
    table(name, about, &bounds)
}

fn table(name: &str, about: &str, values: &[u32]) -> String {
    let mut out = format!("/// {about}\nconst {name}: [u32; {}] = [\n", values.len());
    for line in values.chunks(PER_LINE) {
        let line: Vec<String> = line.iter().map(|value| format!("{value:#x}")).collect();
        writeln!(out, "    {},", line.join(", ")).expect("a string takes any text");
    }
    out + "]\n"
}

/// `c` read as the letter before a capital sigma, which is written "ς" when
/// it ends a word. The standard library does not export `Cased` nor
/// `Case_Ignorable`, but its `to_lowercase` follows them.
fn ends_a_word(before: &str) -> bool {
    format!("{before}Σ").to_lowercase().ends_with('ς')
}

pub fn unicode_data() -> String {
    let cased = |c: char| ends_a_word(&c.to_string());
    let ignorable = |c: char| !cased(c) && ends_a_word(&format!("A{c}"));
    let mut expansions = Vec::new();
    for c in scalars() {
        let upper: Vec<char> = c.to_uppercase().collect();
        if upper.len() > 1 {
            expansions.push(u32::from(c));
            expansions.extend((0..3).map(|at| upper.get(at).map_or(0, |c| u32::from(*c))));
        }
    }
    [
        "/// Written by `murmur-oracle tables`; do not edit by hand.\nnamespace murmur.unicode\n"
            .to_string(),
        ranges(
            "UPPERCASE",
            "Rust's `char::is_uppercase`: the start of each range, then its end, left out.",
            char::is_uppercase,
        ),
        ranges(
            "LOWERCASE",
            "Rust's `char::is_lowercase`, as [[UPPERCASE]].",
            char::is_lowercase,
        ),
        ranges(
            "CASED",
            "What a final sigma follows, as [[UPPERCASE]].",
            cased,
        ),
        ranges(
            "CASE_IGNORABLE",
            "What a final sigma's context looks through, as [[UPPERCASE]].",
            ignorable,
        ),
        table(
            "UPPER_EXPANSIONS",
            "The scalars whose uppercase is several, each with up to 3 of them, 0 where there are fewer.",
            &expansions,
        ),
    ]
    .join("\n")
}

pub fn common_words() -> String {
    let mut words: Vec<&str> =
        include_str!("../../../src-tauri/src/audio_toolkit/common_words.txt")
            .lines()
            .collect();
    words.sort_unstable();
    words.dedup();
    let mut out = format!(
        "/// Written by `murmur-oracle tables` from\n\
         /// `src-tauri/src/audio_toolkit/common_words.txt`; do not edit by hand.\n\
         namespace murmur.text\n\n\
         /// Everyday English and French words, lowercase, in byte order.\n\
         const COMMON_WORDS: [str; {}] = [\n",
        words.len()
    );
    for line in words.chunks(PER_LINE) {
        writeln!(out, "    \"{}\",", line.join("\", \"")).expect("a string takes any text");
    }
    out + "]\n"
}
