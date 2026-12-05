use super::*;

fn entry(source: Source, text: &str) -> LiveEntry {
    LiveEntry {
        source,
        start_ms: 0,
        end_ms: 1_000,
        text: text.to_string(),
        kind: LiveEntryKind::Speech,
    }
}

fn watch(words: &[&str]) -> Watch {
    Watch::new(
        &words
            .iter()
            .map(|word| word.to_string())
            .collect::<Vec<_>>(),
    )
}

#[test]
fn a_name_matches_whatever_its_case_accents_and_punctuation() {
    let watch = watch(&["Zoé", "Jane Doe"]);
    assert_eq!(watch.find("Thanks, ZOE! Over to you."), Some("Zoé"));
    assert_eq!(watch.find("I think jane-doe has it"), Some("Jane Doe"));
    assert_eq!(watch.find("Jane's numbers"), None, "only the whole phrase");
}

#[test]
fn only_whole_words_match() {
    let watch = watch(&["Ann", "budget"]);
    assert_eq!(watch.find("Annual planning and the budgets"), None);
    assert_eq!(watch.find("Ann, the budget is late"), Some("Ann"));
    assert_eq!(watch.find("What about the budget?"), Some("budget"));
}

#[test]
fn blank_words_never_match() {
    let watch = watch(&["", "  ", "--"]);
    assert_eq!(watch.find("anything at all"), None);
}

#[test]
fn only_the_remote_side_alerts() {
    let watch = watch(&["Jane"]);
    assert_eq!(watch.heard_in(&[entry(Source::Mic, "I'm Jane")]), None);
    let mut gap = entry(Source::System, "Jane");
    gap.kind = LiveEntryKind::Gap;
    assert_eq!(watch.heard_in(&[gap]), None);
    assert_eq!(
        watch.heard_in(&[
            entry(Source::Mic, "Hello"),
            entry(Source::System, "Jane, what do you think?"),
        ]),
        Some("Jane")
    );
}

#[test]
fn a_word_alerts_once_in_a_while() {
    let mut recent = Recent::default();
    let start = Instant::now();
    assert!(recent.admit("Jane", start));
    assert!(!recent.admit("jane", start + Duration::from_secs(5)));
    assert!(recent.admit("budget", start + Duration::from_secs(5)));
    assert!(recent.admit("Jane", start + REPEAT_AFTER));
}
