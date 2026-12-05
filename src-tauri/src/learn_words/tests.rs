use super::diff::{contains_word, edited_span, extract_corrections, Correction, Rejected};
use super::gate::Gate;
use super::observer::{normalize_line_breaks, watch_with, Fields, WatchConfig};
use super::store::{CorrectionStore, REQUIRED_FIXES};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

#[test]
fn fixing_murmure_to_murmur_twice_offers_murmur_and_once_offers_nothing() {
    let mut store = CorrectionStore::default();
    let first = extract_corrections("I use Murmure every day", "I use Murmur every day").unwrap();
    assert_eq!(
        first,
        vec![Correction {
            heard_as: "Murmure".into(),
            word: "Murmur".into(),
        }]
    );
    assert!(
        store.record(&first, &[]).is_empty(),
        "one fix offers nothing"
    );

    let second = extract_corrections("Open Murmure settings", "Open Murmur settings").unwrap();
    assert_eq!(store.record(&second, &[]), vec!["Murmur".to_string()]);
}

#[test]
fn single_word_dictation_fix_works_and_expansion_is_rejected() {
    let fix = extract_corrections("Murmure", "Murmur").unwrap();
    assert_eq!(
        fix,
        vec![Correction {
            heard_as: "Murmure".into(),
            word: "Murmur".into(),
        }]
    );
    assert!(matches!(
        extract_corrections("Murmure", "Murmur is a great app"),
        Err(Rejected::TooLarge { .. })
    ));
}

#[test]
fn heard_as_matches_case_insensitively_across_two_fixes() {
    let mut store = CorrectionStore::default();
    let first = extract_corrections("Murmure works well", "Murmur works well").unwrap();
    let second = extract_corrections("I like murmure a lot", "I like Murmur a lot").unwrap();
    assert!(store.record(&first, &[]).is_empty());
    assert_eq!(store.record(&second, &[]), vec!["Murmur".to_string()]);
}

#[test]
fn different_mishearings_do_not_combine() {
    let mut store = CorrectionStore::default();
    let first = extract_corrections("I use Murmure here", "I use Murmur here").unwrap();
    let second = extract_corrections("I use Mirror here", "I use Murmur here").unwrap();
    assert!(store.record(&first, &[]).is_empty());
    assert!(store.record(&second, &[]).is_empty());
}

#[test]
fn large_rewrites_over_sixty_percent_are_ignored() {
    // 4 of 5 words replaced = 80 % > 60 %
    let err = extract_corrections(
        "one two three four Murmure",
        "alpha beta gamma delta Murmur",
    )
    .unwrap_err();
    assert!(matches!(err, Rejected::TooLarge { .. }));

    // 3 of 5 words replaced = 60 % (at threshold, allowed when a word-level fix exists)
    let ok = extract_corrections("this two that four Murmure", "with two from four Murmur");
    assert_eq!(
        ok.unwrap(),
        vec![Correction {
            heard_as: "Murmure".into(),
            word: "Murmur".into(),
        }]
    );

    // 3 of 4 words replaced = 75 % > 60 %
    let err = extract_corrections("one two three four", "alpha beta gamma four").unwrap_err();
    assert!(matches!(err, Rejected::TooLarge { .. }));
}

#[test]
fn sentences_and_multi_word_replacements_are_ignored() {
    let err = extract_corrections(
        "We met at the office today",
        "We met at the brand new downtown office today",
    )
    .unwrap_err();
    assert!(matches!(err, Rejected::NoCandidate { .. }));
}

#[test]
fn everyday_lowercase_words_numbers_and_sentence_start_caps_are_ignored() {
    // Everyday lowercase words
    assert!(matches!(
        extract_corrections("Put it over their please", "Put it over there please"),
        Err(Rejected::NoCandidate { .. })
    ));
    // Number-only change
    assert!(matches!(
        extract_corrections("We ship in Q3 this year", "We ship in Q4 this year"),
        Err(Rejected::NoCandidate { .. })
    ));
    // Sentence-start capitalization only
    assert!(matches!(
        extract_corrections("murmur is ready now", "Murmur is ready now"),
        Err(Rejected::NoCandidate { .. })
    ));
    // Mid-sentence capitalization of non-everyday word is accepted
    assert_eq!(
        extract_corrections("I love murmur today", "I love Murmur today").unwrap(),
        vec![Correction {
            heard_as: "murmur".into(),
            word: "Murmur".into(),
        }]
    );
    // Internal casing even at sentence start ("iphone" -> "iPhone") is accepted
    assert_eq!(
        extract_corrections("iphone is charged", "iPhone is charged").unwrap(),
        vec![Correction {
            heard_as: "iphone".into(),
            word: "iPhone".into(),
        }]
    );
}

#[test]
fn shared_elisions_and_possessives_are_stripped() {
    assert_eq!(
        extract_corrections("Je parle d'Murmure ici", "Je parle d'Murmur ici").unwrap(),
        vec![Correction {
            heard_as: "Murmure".into(),
            word: "Murmur".into(),
        }]
    );
    assert_eq!(
        extract_corrections("Open Murmure's menu", "Open Murmur's menu").unwrap(),
        vec![Correction {
            heard_as: "Murmure".into(),
            word: "Murmur".into(),
        }]
    );
}

#[test]
fn two_words_joined_into_one_custom_word_are_extracted() {
    assert_eq!(
        extract_corrections("We run Mur mur locally", "We run Murmur locally").unwrap(),
        vec![Correction {
            heard_as: "Mur mur".into(),
            word: "Murmur".into(),
        }]
    );
}

#[test]
fn latin_word_fixed_inside_cjk_text_is_extracted_and_cjk_runs_are_skipped() {
    assert_eq!(
        extract_corrections("我们用Murmure记录", "我们用Murmur记录").unwrap(),
        vec![Correction {
            heard_as: "Murmure".into(),
            word: "Murmur".into(),
        }]
    );
    assert!(matches!(
        extract_corrections("今天天气很好", "明天天气很好"),
        Err(Rejected::NoCandidate { .. })
    ));
}

#[test]
fn existing_custom_words_and_dismissed_words_are_skipped() {
    let mut store = CorrectionStore::default();
    let fix = vec![Correction {
        heard_as: "Murmure".into(),
        word: "Murmur".into(),
    }];
    // Already in custom words
    assert!(store.record(&fix, &["Murmur".into()]).is_empty());
    assert!(store.record(&fix, &["Murmur".into()]).is_empty());

    // Dismissed
    store.dismiss("Murmur");
    assert!(store.is_dismissed("murmur"));
    assert!(store.record(&fix, &[]).is_empty());
    assert!(store.record(&fix, &[]).is_empty());
}

#[test]
fn store_persists_word_pairs_only_and_sanitizes_invalid_entries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("correction_counts.json");

    let mut store = CorrectionStore::default();
    let fix = vec![Correction {
        heard_as: "Murmure".into(),
        word: "Murmur".into(),
    }];
    assert!(store.record(&fix, &[]).is_empty());
    store.dismiss("Ignored");
    store.save(&path).unwrap();

    let reloaded = CorrectionStore::load(&path);
    assert_eq!(reloaded.pairs.len(), 1);
    assert_eq!(reloaded.pairs[0].heard_as, "murmure");
    assert_eq!(reloaded.pairs[0].word, "Murmur");
    assert_eq!(reloaded.pairs[0].count, 1);
    assert!(reloaded.is_dismissed("Ignored"));

    // Corrupt or sentence-bearing entries are dropped on load.
    std::fs::write(
        &path,
        r#"{"pairs":[{"heard_as":"one two three words","word":"Murmur","count":1},{"heard_as":"ok","word":"two words","count":1},{"heard_as":"murmure","word":"Murmur","count":1}],"dismissed":["a b","Good"]}"#,
    )
    .unwrap();
    let sanitized = CorrectionStore::load(&path);
    assert_eq!(sanitized.pairs.len(), 1);
    assert_eq!(sanitized.pairs[0].word, "Murmur");
    assert_eq!(sanitized.dismissed, vec!["Good".to_string()]);
    assert_eq!(REQUIRED_FIXES, 2);
}

#[test]
fn edited_span_extracts_only_the_pasted_region() {
    let before = "Prefix: I use Murmure here. Suffix.";
    let after = "Prefix: I use Murmur here. Suffix.";
    assert_eq!(
        edited_span(before, "I use Murmure here.", after),
        Some("I use Murmur here.")
    );
    // Surrounding text changed -> None
    assert_eq!(
        edited_span(
            before,
            "I use Murmure here.",
            "Changed: I use Murmur here. Suffix."
        ),
        None
    );
}

struct FakeFields {
    focus_sequence: RefCell<VecDeque<Option<u32>>>,
    text_sequence: RefCell<VecDeque<Option<String>>>,
}

impl FakeFields {
    fn new(focus: Vec<Option<u32>>, texts: Vec<Option<String>>) -> Self {
        Self {
            focus_sequence: RefCell::new(focus.into()),
            text_sequence: RefCell::new(texts.into()),
        }
    }
}

impl Fields for FakeFields {
    type Field = u32;

    fn focused(&self) -> Option<u32> {
        self.focus_sequence.borrow_mut().pop_front().flatten()
    }

    fn same(&self, a: &u32, b: &u32) -> bool {
        a == b
    }

    fn text(&self, _field: &u32, _max: usize) -> Option<String> {
        self.text_sequence.borrow_mut().pop_front().flatten()
    }
}

fn fast_config() -> WatchConfig {
    WatchConfig {
        settle_delay: Duration::ZERO,
        poll_interval: Duration::ZERO,
        watch_window: Duration::from_secs(5),
    }
}

#[test]
fn watcher_reports_settled_edit_once_and_ignores_unstable_typing() {
    // Initial read, then unstable half-typed "Murmu", then 4 settled polls of "Murmur", then field cleared.
    let fields = FakeFields::new(
        vec![
            Some(1), // focused right after the paste
            Some(1), // still focused after the settle delay
            Some(1),
            Some(1),
            Some(1),
            Some(1),
            Some(1),
            Some(1),
            Some(1),
        ],
        vec![
            Some("I use Murmure".into()), // before
            Some("I use Murmu".into()),   // half-typed (1 poll)
            Some("I use Murmur".into()),  // settled 1
            Some("I use Murmur".into()),  // settled 2
            Some("I use Murmur".into()),  // settled 3
            Some("I use Murmur".into()),  // settled 4 -> emits mid-watch
            Some("I use Murmur".into()),  // settled 5 -> deduplicated
            Some(String::new()),          // sent / cleared
        ],
    );

    let mut seen = Vec::new();
    watch_with(
        &fields,
        "I use Murmure",
        fast_config(),
        || true,
        |batch| {
            seen.extend(batch);
        },
    );
    assert_eq!(
        seen,
        vec![Correction {
            heard_as: "Murmure".into(),
            word: "Murmur".into(),
        }]
    );
}

#[test]
fn watcher_skips_secure_or_unfocused_fields() {
    // `focused()` returns None (e.g. password field or password manager)
    let fields = FakeFields::new(vec![None], vec![Some("I use Murmure".into())]);
    let mut seen = Vec::new();
    watch_with(
        &fields,
        "I use Murmure",
        fast_config(),
        || true,
        |batch| {
            seen.extend(batch);
        },
    );
    assert!(seen.is_empty());

    // Field becomes secure mid-watch (`text()` returns None)
    let fields = FakeFields::new(
        vec![Some(1), Some(1), Some(1)],
        vec![Some("I use Murmure".into()), None],
    );
    watch_with(
        &fields,
        "I use Murmure",
        fast_config(),
        || true,
        |batch| {
            seen.extend(batch);
        },
    );
    assert!(seen.is_empty());
}

#[test]
fn watcher_flushes_settled_edit_when_stopped_by_next_dictation() {
    let fields = FakeFields::new(
        vec![Some(1), Some(1), Some(1), Some(1), Some(1)],
        vec![
            Some("I use Murmure".into()),  // before
            Some("I use Murmur".into()),   // poll 1
            Some("I use Murmur".into()),   // poll 2 -> stable
            Some("next dictation".into()), // must never be read after stop
        ],
    );
    let mut polls = 0;
    let mut seen = Vec::new();
    watch_with(
        &fields,
        "I use Murmure",
        fast_config(),
        || {
            polls += 1;
            // before and after the settle delay (1, 2), poll 1 (3), poll 2 (4),
            // stop before poll 3 (5)
            polls <= 4
        },
        |batch| seen.extend(batch),
    );
    assert_eq!(
        seen,
        vec![Correction {
            heard_as: "Murmure".into(),
            word: "Murmur".into(),
        }]
    );
    // The 4th snapshot was never consumed because `is_current` returned false.
    assert_eq!(fields.text_sequence.borrow().len(), 1);
}

fn murmur_fix() -> Vec<Correction> {
    vec![Correction {
        heard_as: "Murmure".into(),
        word: "Murmur".into(),
    }]
}

fn watch(fields: &FakeFields, inserted: &str) -> Vec<Correction> {
    let mut seen = Vec::new();
    watch_with(
        fields,
        inserted,
        fast_config(),
        || true,
        |batch| seen.extend(batch),
    );
    seen
}

#[test]
fn a_watch_starting_while_learning_is_turned_off_never_runs() {
    use std::sync::mpsc;
    let gate = Gate::new();
    let (checked, off_may_start) = mpsc::channel();
    let ticket = std::thread::scope(|scope| {
        let starting = scope.spawn(|| {
            gate.start_watch(|| {
                // The watch read "Suggest"; Off is clicked now.
                checked.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(100));
                false
            })
        });
        off_may_start.recv().unwrap();
        gate.turn_off(|| Ok::<(), ()>(())).unwrap();
        starting.join().unwrap()
    })
    .expect("the watch started before Off");
    assert!(!gate.is_watching(&ticket), "Off stops the watch it raced");
    assert_eq!(gate.commit(&ticket, || ()), None);

    // After Off, a watch does not start at all.
    assert!(gate.start_watch(|| true).is_none());
}

#[test]
fn a_correction_read_before_off_takes_no_effect_after_it() {
    let gate = Gate::new();
    let ticket = gate.start_watch(|| false).unwrap();
    // The correction was read while Suggest was on; Off lands before it commits.
    gate.turn_off(|| Ok::<(), ()>(())).unwrap();
    let mut offered = false;
    assert_eq!(gate.commit(&ticket, || offered = true), None);
    assert!(!offered);
}

#[test]
fn a_failed_off_save_keeps_the_watch_and_its_effects() {
    let gate = Gate::new();
    let ticket = gate.start_watch(|| false).unwrap();
    assert_eq!(
        gate.turn_off(|| Err::<(), _>("disk full")),
        Err("disk full")
    );
    assert!(gate.is_watching(&ticket));
    assert_eq!(gate.commit(&ticket, || 1), Some(1));
}

#[test]
fn the_next_dictation_ends_the_watch_but_keeps_what_was_settled() {
    let gate = Gate::new();
    let ticket = gate.start_watch(|| false).unwrap();
    gate.stop_watch();
    assert!(!gate.is_watching(&ticket));
    assert_eq!(gate.commit(&ticket, || 1), Some(1));
}

#[test]
fn a_full_custom_word_list_is_an_error_and_a_known_word_is_not() {
    let mut words: Vec<String> = (0..crate::settings::MAX_CUSTOM_WORDS)
        .map(|index| format!("Word{index}"))
        .collect();
    assert_eq!(super::push_custom_word(&mut words, "Word3"), Ok(false));
    assert!(super::push_custom_word(&mut words, "Murmur").is_err());
    assert_eq!(words.len(), crate::settings::MAX_CUSTOM_WORDS);
    words.pop();
    assert_eq!(super::push_custom_word(&mut words, "Murmur"), Ok(true));
}

struct WindowsLikeFields(FakeFields);

impl Fields for WindowsLikeFields {
    type Field = u32;
    const NORMALIZES_LINE_BREAKS: bool = true;

    fn focused(&self) -> Option<u32> {
        self.0.focused()
    }

    fn same(&self, a: &u32, b: &u32) -> bool {
        a == b
    }

    fn text(&self, field: &u32, max: usize) -> Option<String> {
        self.0
            .text(field, max)
            .map(|text| normalize_line_breaks(&text))
    }
}

#[test]
fn a_transcript_with_windows_line_breaks_is_found_in_the_field() {
    let fields = WindowsLikeFields(FakeFields::new(
        vec![Some(1); 4],
        vec![
            Some("I use Murmure\r\nevery day".into()),
            Some("I use Murmur\r\nevery day".into()),
            Some("I use Murmur\r\nevery day".into()),
            Some(String::new()),
        ],
    ));
    let mut seen = Vec::new();
    watch_with(
        &fields,
        "I use Murmure\r\nevery day",
        fast_config(),
        || true,
        |batch| seen.extend(batch),
    );
    assert_eq!(seen, murmur_fix());
}

#[test]
fn the_same_text_twice_in_the_field_is_not_watched() {
    let before = "I use Murmure. I use Murmure.";
    assert_eq!(edited_span(before, "I use Murmure.", before), None);
    let fields = FakeFields::new(
        vec![Some(1); 5],
        vec![
            Some(before.into()),
            Some("I use Murmur. I use Murmure.".into()),
            Some("I use Murmur. I use Murmure.".into()),
            Some(String::new()),
        ],
    );
    assert!(watch(&fields, "I use Murmure.").is_empty());
}

#[test]
fn decomposed_and_composed_accents_give_the_same_word() {
    let composed = vec![Correction {
        heard_as: "Caffay".into(),
        word: "Café".into(),
    }];
    for edited in [
        "I visited Café today",
        "I visited Cafe\u{301} today",
        "I visited Cafe\u{301}.",
        "I visited Café.",
    ] {
        let inserted = if edited.ends_with('.') {
            "I visited Caffay."
        } else {
            "I visited Caffay today"
        };
        assert_eq!(
            extract_corrections(inserted, edited).unwrap(),
            composed,
            "{edited}"
        );
    }
    // A mark that has no composed form stays on the word.
    assert_eq!(
        extract_corrections("Meet Zoe at noon", "Meet Zoe\u{308}\u{301} at noon").unwrap()[0]
            .word
            .chars()
            .last(),
        Some('\u{301}')
    );
}

#[test]
fn focus_moving_to_another_field_during_the_settle_delay_stops_the_watch() {
    // Field 2 holds the same text as the field the paste went to.
    let fields = FakeFields::new(
        vec![Some(1), Some(2), Some(2), Some(2), Some(2)],
        vec![
            Some("I use Murmure".into()),
            Some("I use Murmur".into()),
            Some("I use Murmur".into()),
            Some(String::new()),
        ],
    );
    assert!(watch(&fields, "I use Murmure").is_empty());
    assert_eq!(
        fields.text_sequence.borrow().len(),
        4,
        "field 2 is never read"
    );
}

#[test]
fn a_fix_undone_before_the_watch_ends_is_not_recorded() {
    let fields = FakeFields::new(
        vec![Some(1), Some(1), Some(1), Some(1), Some(1), None],
        vec![
            Some("I use Murmure".into()),
            Some("I use Murmur".into()),
            Some("I use Murmur".into()),  // settled
            Some("I use Murmure".into()), // undone, then focus leaves
        ],
    );
    assert!(watch(&fields, "I use Murmure").is_empty());

    // A fix still in the field when focus leaves, next to typing that has not
    // settled, is recorded.
    let fields = FakeFields::new(
        vec![Some(1), Some(1), Some(1), Some(1), Some(1), None],
        vec![
            Some("I use Murmure".into()),
            Some("I use Murmur".into()),
            Some("I use Murmur".into()),
            Some("I use Murmur dai".into()),
        ],
    );
    assert_eq!(watch(&fields, "I use Murmure"), murmur_fix());
    assert!(contains_word("Open d'Murmur's menu.", "Murmur"));
    assert!(!contains_word("Open Murmure", "Murmur"));
}

#[test]
fn a_word_that_could_not_be_offered_is_offered_at_the_next_fix() {
    let mut store = CorrectionStore::default();
    store.record(&murmur_fix(), &[]);
    assert_eq!(store.record(&murmur_fix(), &[]), vec!["Murmur".to_string()]);
    // The pill could not show (overlay off): nothing was delivered.
    assert_eq!(store.due(&[]), vec!["Murmur".to_string()]);

    // One more fix of anything offers it again, and fixing it again does not
    // count it twice.
    store.record(&murmur_fix(), &[]);
    assert_eq!(store.due(&[]), vec!["Murmur".to_string()]);
    assert!(store.pairs.is_empty());

    store.delivered("Murmur");
    assert!(store.due(&[]).is_empty());

    // A word added or dismissed meanwhile is no longer due.
    store.pending = vec!["Murmur".into(), "Kubernetes".into()];
    store.dismiss("kubernetes");
    assert_eq!(store.due(&["Murmur".into()]), Vec::<String>::new());
}

#[test]
fn dismissing_many_words_keeps_the_first_dismissal() {
    let mut store = CorrectionStore::default();
    store.dismiss("Murmur");
    for index in 0..300 {
        store.dismiss(&format!("Word{index}"));
    }
    assert!(store.is_dismissed("Murmur"));
    store.record(&murmur_fix(), &[]);
    assert!(store.record(&murmur_fix(), &[]).is_empty());

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("correction_counts.json");
    store.save(&path).unwrap();
    assert!(CorrectionStore::load(&path).is_dismissed("Murmur"));
}
