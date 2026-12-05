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
    assert!(watch.heard_in(&[entry(Source::Mic, "I'm Jane")]).is_empty());
    let mut gap = entry(Source::System, "Jane");
    gap.kind = LiveEntryKind::Gap;
    assert!(watch.heard_in(&[gap]).is_empty());
    assert_eq!(
        watch.heard_in(&[
            entry(Source::Mic, "Hello"),
            entry(Source::System, "Jane, what do you think?"),
        ]),
        vec!["Jane"]
    );
}

#[test]
fn a_word_alerts_once_in_a_while() {
    let mut recent = Recent::default();
    let start = Instant::now();
    assert_eq!(recent.first_due(&["Jane"], start), Some("Jane"));
    recent.alerted("Jane", start);
    let soon = start + Duration::from_secs(5);
    assert_eq!(recent.first_due(&["jane"], soon), None);
    assert_eq!(recent.first_due(&["budget"], soon), Some("budget"));
    assert_eq!(
        recent.first_due(&["Jane"], start + REPEAT_AFTER),
        Some("Jane")
    );
}

#[test]
fn a_word_said_again_leaves_the_next_word_its_turn() {
    let watch = watch(&["budget", "Zoé"]);
    let mut recent = Recent::default();
    let start = Instant::now();
    recent.alerted("budget", start);
    let heard = watch.heard_in(&[entry(Source::System, "Budget, please ask Zoé")]);
    assert_eq!(heard, vec!["budget", "Zoé"]);
    assert_eq!(
        recent.first_due(&heard, start + Duration::from_secs(5)),
        Some("Zoé")
    );
}

#[test]
fn a_notice_that_did_not_show_does_not_start_the_wait() {
    let recent = Recent::default();
    let start = Instant::now();
    assert_eq!(recent.first_due(&["Jane"], start), Some("Jane"));
    // The overlay was busy, so nothing was recorded: the next time counts.
    assert_eq!(
        recent.first_due(&["Jane"], start + Duration::from_secs(1)),
        Some("Jane")
    );
}
