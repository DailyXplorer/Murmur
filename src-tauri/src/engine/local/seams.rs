//! Joins the texts of a dictation's pieces. The model reads each piece as a
//! whole, so a cut inside a sentence can leave a period before the word that
//! goes on, or a capital on the word a piece starts with. Two repairs only,
//! each deterministic and cautious: a period is dropped before a piece that
//! starts in lowercase, and the capital of a piece's first word is dropped
//! after a piece that ends without punctuation when the same word appears in
//! lowercase elsewhere in the dictation, so a name keeps its capital.

/// The pieces' texts, empty ones left out, joined by a space.
pub fn join(texts: Vec<String>) -> String {
    let texts: Vec<&str> = texts
        .iter()
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
        .collect();
    let mut joined = String::new();
    for (index, text) in texts.iter().enumerate() {
        if index == 0 {
            joined.push_str(text);
            continue;
        }
        if starts_lowercase(text) && ends_with_one_period(&joined) {
            joined.pop();
        }
        joined.push(' ');
        match lowered_start(&joined, text, &texts) {
            Some(lowered) => joined.push_str(&lowered),
            None => joined.push_str(text),
        }
    }
    joined
}

fn starts_lowercase(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_lowercase)
}

/// A sentence's period, not an ellipsis nor the dot of an abbreviation such
/// as "U.S.": a letter comes before it, and no period two characters back.
fn ends_with_one_period(text: &str) -> bool {
    let mut last = text.chars().rev();
    matches!(
        (last.next(), last.next(), last.next()),
        (Some('.'), Some(letter), before) if letter.is_alphabetic() && before != Some('.')
    )
}

/// `text` with its first word in lowercase, when `before` ends inside a
/// sentence and that word, written in capitals only by the cut, appears in
/// lowercase in another piece.
fn lowered_start(before: &str, text: &str, texts: &[&str]) -> Option<String> {
    let last = before.trim_end().chars().last()?;
    if !(last.is_alphanumeric() || last == ',') {
        return None;
    }
    let word: &str = text.split(|c: char| !c.is_alphabetic()).next()?;
    let mut chars = word.chars();
    let first = chars.next()?;
    let rest = chars.as_str();
    if !first.is_uppercase() || rest.is_empty() || rest.chars().any(|c| !c.is_lowercase()) {
        return None;
    }
    let lowered: String = first.to_lowercase().chain(rest.chars()).collect();
    let appears = texts.iter().any(|other| {
        other
            .split(|c: char| !c.is_alphabetic())
            .any(|candidate| candidate == lowered)
    });
    appears.then(|| format!("{lowered}{}", &text[word.len()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(texts: &[&str]) -> String {
        join(texts.iter().map(|text| (*text).to_string()).collect())
    }

    #[test]
    fn pieces_are_joined_by_one_space_and_empty_ones_left_out() {
        assert_eq!(
            joined(&["Hello there.", "", " How are you? "]),
            "Hello there. How are you?"
        );
        assert_eq!(joined(&[]), "");
    }

    #[test]
    fn a_period_before_a_piece_that_goes_on_in_lowercase_is_dropped() {
        assert_eq!(
            joined(&["We will invite them.", "and the others next week."]),
            "We will invite them and the others next week."
        );
    }

    #[test]
    fn an_ellipsis_an_abbreviation_and_a_sentence_end_stay() {
        assert_eq!(joined(&["Wait...", "then go."]), "Wait... then go.");
        assert_eq!(
            joined(&["Born in the U.S.", "and raised."]),
            "Born in the U.S. and raised."
        );
        assert_eq!(joined(&["It works.", "The end."]), "It works. The end.");
        assert_eq!(joined(&["Is it?", "yes."]), "Is it? yes.");
    }

    #[test]
    fn a_capital_the_cut_gave_is_dropped_when_the_word_is_lowercase_elsewhere() {
        assert_eq!(
            joined(&["the review is on", "Thursday so the team can meet the team"]),
            "the review is on Thursday so the team can meet the team"
        );
        assert_eq!(
            joined(&[
                "we will invite",
                "Them for an interview, them and the others"
            ]),
            "we will invite them for an interview, them and the others"
        );
    }

    #[test]
    fn names_the_pronoun_and_sentence_starts_keep_their_capital() {
        // "Sarah" never appears in lowercase.
        assert_eq!(
            joined(&["and then", "Sarah wrote it"]),
            "and then Sarah wrote it"
        );
        assert_eq!(
            joined(&["and then", "I wrote it, i think"]),
            "and then I wrote it, i think"
        );
        assert_eq!(
            joined(&["It works.", "Then it stops, then"]),
            "It works. Then it stops, then"
        );
        assert_eq!(
            joined(&["and then", "NASA called nasa"]),
            "and then NASA called nasa"
        );
    }

    #[test]
    fn accented_words_are_lowered_too() {
        assert_eq!(
            joined(&["nous allons", "Étudier le dossier et étudier"]),
            "nous allons étudier le dossier et étudier"
        );
    }
}
