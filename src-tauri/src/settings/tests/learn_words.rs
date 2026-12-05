use super::*;

#[test]
fn learn_words_mode_defaults_to_suggest_and_falls_back_on_unknown() {
    let mut stored = default_settings_json();
    stored.as_object_mut().unwrap().remove("learn_words_mode");
    assert_eq!(
        parse_stored_settings(&stored).0.learn_words_mode,
        LearnWordsMode::Suggest
    );

    for (mode, name) in [
        (LearnWordsMode::Off, "off"),
        (LearnWordsMode::Suggest, "suggest"),
        (LearnWordsMode::Auto, "auto"),
    ] {
        assert_eq!(serde_json::to_value(mode).unwrap(), name);
        let mut stored = default_settings_json();
        stored["learn_words_mode"] = serde_json::json!(name);
        assert_eq!(parse_stored_settings(&stored).0.learn_words_mode, mode);
    }

    let mut stored = default_settings_json();
    stored["learn_words_mode"] = serde_json::json!("always");
    stored["selected_language"] = serde_json::json!("fr");
    let salvaged = salvage_settings(&stored);
    assert_eq!(salvaged.learn_words_mode, LearnWordsMode::Suggest);
    assert_eq!(salvaged.selected_language, "fr");
}
