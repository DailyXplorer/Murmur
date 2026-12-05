use super::*;
use crate::operation::OperationId;
use std::collections::HashSet;

const ALL_COMMANDS: &[VoiceCommand] = &[
    VoiceCommand::ScrollDown,
    VoiceCommand::ScrollUp,
    VoiceCommand::ScrollToTop,
    VoiceCommand::ScrollToBottom,
    VoiceCommand::GoBack,
    VoiceCommand::GoForward,
    VoiceCommand::ReloadPage,
    VoiceCommand::NextTab,
    VoiceCommand::PreviousTab,
    VoiceCommand::SelectAll,
    VoiceCommand::ZoomIn,
    VoiceCommand::ZoomOut,
];

#[test]
fn command_tables_are_normalized_unique_and_cover_every_command() {
    for (name, table) in [("en", EN_COMMANDS), ("fr", FR_COMMANDS)] {
        let mut seen = HashSet::new();
        for &(phrase, command) in table {
            assert_eq!(
                normalize_phrase(phrase).as_deref(),
                Some(phrase),
                "{name} phrase {phrase:?} is not canonical"
            );
            assert!(
                seen.insert(phrase),
                "duplicate {name} phrase {phrase:?} for {command:?}"
            );
        }
        for &command in ALL_COMMANDS {
            assert!(
                table.iter().any(|&(_, candidate)| candidate == command),
                "{name} table is missing a phrase for {command:?}"
            );
        }
    }
}

#[test]
fn english_commands_match_with_case_whitespace_and_sentence_end() {
    let cases = [
        ("scroll down", VoiceCommand::ScrollDown),
        ("Scroll down.", VoiceCommand::ScrollDown),
        ("  SCROLL DOWN!  ", VoiceCommand::ScrollDown),
        ("Page down.", VoiceCommand::ScrollDown),
        ("Scroll up.", VoiceCommand::ScrollUp),
        ("Page up", VoiceCommand::ScrollUp),
        ("Scroll to top.", VoiceCommand::ScrollToTop),
        ("Scroll to the top.", VoiceCommand::ScrollToTop),
        ("Scroll to bottom.", VoiceCommand::ScrollToBottom),
        ("Scroll to the bottom.", VoiceCommand::ScrollToBottom),
        ("Go back.", VoiceCommand::GoBack),
        ("Navigate back.", VoiceCommand::GoBack),
        ("Go forward.", VoiceCommand::GoForward),
        ("Navigate forward.", VoiceCommand::GoForward),
        ("Reload page.", VoiceCommand::ReloadPage),
        ("Refresh page.", VoiceCommand::ReloadPage),
        ("Next tab.", VoiceCommand::NextTab),
        ("Previous tab.", VoiceCommand::PreviousTab),
        ("Select all.", VoiceCommand::SelectAll),
        ("Zoom in.", VoiceCommand::ZoomIn),
        ("Zoom out.", VoiceCommand::ZoomOut),
    ];

    for (input, expected) in cases {
        assert_eq!(match_command(input, "en"), Some(expected), "en: {input:?}");
        assert_eq!(
            match_command(input, "en-US"),
            Some(expected),
            "en-US: {input:?}"
        );
        assert_eq!(
            match_command(input, "auto"),
            Some(expected),
            "auto: {input:?}"
        );
    }
}

#[test]
fn french_commands_match_with_case_apostrophes_and_french_punctuation() {
    let cases = [
        ("Défiler vers le bas.", VoiceCommand::ScrollDown),
        ("Faire défiler vers le bas.", VoiceCommand::ScrollDown),
        ("Défile vers le bas\u{202f}!", VoiceCommand::ScrollDown),
        ("Défilez vers le bas !", VoiceCommand::ScrollDown),
        ("Descendre la page.", VoiceCommand::ScrollDown),
        ("Défiler vers le haut.", VoiceCommand::ScrollUp),
        ("Faire défiler vers le haut.", VoiceCommand::ScrollUp),
        ("Monter la page.", VoiceCommand::ScrollUp),
        ("Remonter la page.", VoiceCommand::ScrollUp),
        ("Aller en haut de la page.", VoiceCommand::ScrollToTop),
        ("Remonter en haut de la page.", VoiceCommand::ScrollToTop),
        ("Aller en bas de la page.", VoiceCommand::ScrollToBottom),
        ("Descendre en bas de la page.", VoiceCommand::ScrollToBottom),
        ("Revenir en arrière.", VoiceCommand::GoBack),
        ("Retour en arrière.", VoiceCommand::GoBack),
        ("Page précédente.", VoiceCommand::GoBack),
        ("Page suivante.", VoiceCommand::GoForward),
        ("Aller à la page suivante.", VoiceCommand::GoForward),
        ("Avancer d\u{2019}une page.", VoiceCommand::GoForward),
        ("Avancer d'une page.", VoiceCommand::GoForward),
        ("Recharger la page.", VoiceCommand::ReloadPage),
        ("Actualiser la page.", VoiceCommand::ReloadPage),
        ("Onglet suivant.", VoiceCommand::NextTab),
        ("Onglet précédent.", VoiceCommand::PreviousTab),
        ("Tout sélectionner.", VoiceCommand::SelectAll),
        ("Sélectionner tout.", VoiceCommand::SelectAll),
        // Homophones the local model writes for the same spoken command.
        ("Tout sélectionné.", VoiceCommand::SelectAll),
        ("Tout sélectionnée.", VoiceCommand::SelectAll),
        ("Tout sélectionnés.", VoiceCommand::SelectAll),
        ("Tout sélectionnez.", VoiceCommand::SelectAll),
        ("Sélectionnez tout.", VoiceCommand::SelectAll),
        ("Sélectionne tout.", VoiceCommand::SelectAll),
        ("Rechargez la page.", VoiceCommand::ReloadPage),
        ("Rechargé la page.", VoiceCommand::ReloadPage),
        ("Actualisez la page.", VoiceCommand::ReloadPage),
        ("Actualisé la page.", VoiceCommand::ReloadPage),
        ("Défilé vers le bas.", VoiceCommand::ScrollDown),
        ("Défilé vers le haut.", VoiceCommand::ScrollUp),
        ("Zoom avant.", VoiceCommand::ZoomIn),
        ("Zoom arrière.", VoiceCommand::ZoomOut),
    ];

    for (input, expected) in cases {
        assert_eq!(match_command(input, "fr"), Some(expected), "fr: {input:?}");
        assert_eq!(
            match_command(input, "fr-FR"),
            Some(expected),
            "fr-FR: {input:?}"
        );
        assert_eq!(
            match_command(input, "fr-CA"),
            Some(expected),
            "fr-CA: {input:?}"
        );
        assert_eq!(
            match_command(input, "auto"),
            Some(expected),
            "auto: {input:?}"
        );
    }
}

#[test]
fn language_setting_scopes_which_lists_match() {
    assert_eq!(match_command("Scroll down.", "fr"), None);
    assert_eq!(match_command("Défiler vers le bas.", "en"), None);
    assert_eq!(match_command("Scroll down.", "de"), None);
    assert_eq!(match_command("Go back.", "es"), None);
    assert_eq!(match_command("Défiler vers le bas.", "it"), None);
    assert_eq!(match_command("Zoom in.", "ja"), None);
}

#[test]
fn questions_ellipses_quotes_and_multiline_text_never_trigger() {
    for input in [
        "Scroll down?",
        "Go back?",
        "Défiler vers le bas ?",
        "Revenir en arrière ?",
        "Scroll down...",
        "Go back..",
        "Scroll down…",
        "Go back!!",
        "Go back?!",
        "\"Scroll down\"",
        "« Défiler vers le bas »",
        "(scroll down)",
        "Scroll, down.",
        "Go, back.",
        "Scroll\ndown",
        "Go\r\nback",
        "Scroll down 2",
        "Scroll down.",
    ] {
        if input == "Scroll down." {
            assert_eq!(match_command(input, "auto"), Some(VoiceCommand::ScrollDown));
            continue;
        }
        assert_eq!(
            match_command(input, "auto"),
            None,
            "unexpected match for {input:?}"
        );
    }
}

/// Ordinary short dictations in English and French must never trigger a voice
/// command under any language setting.
#[test]
fn ordinary_short_dictations_corpus_produces_no_false_triggers() {
    const CORPUS: &[&str] = &[
        // Everyday short English replies and phrases
        "Yes.",
        "No.",
        "Okay.",
        "Sure.",
        "Thanks.",
        "Thank you.",
        "Thanks a lot.",
        "Sounds good.",
        "Sounds great.",
        "Got it.",
        "Copy that.",
        "Roger that.",
        "On my way.",
        "See you soon.",
        "See you tomorrow.",
        "Talk soon.",
        "Back in five.",
        "Be right back.",
        "I'll be right back.",
        "Done.",
        "All done.",
        "Looks good to me.",
        "Works for me.",
        "Good morning.",
        "Good night.",
        "Hello.",
        "Hi there.",
        "No problem.",
        "Never mind.",
        "Wait a second.",
        "One moment.",
        "Let me check.",
        "Checking now.",
        "Almost there.",
        "Sent.",
        "Updated.",
        "Fixed.",
        "Merged.",
        // Single-word action words people routinely dictate
        "Back.",
        "Forward.",
        "Up.",
        "Down.",
        "Top.",
        "Bottom.",
        "Next.",
        "Previous.",
        "Scroll.",
        "Tab.",
        "Zoom.",
        "Reload.",
        "Refresh.",
        "Select.",
        "Undo.",
        "Redo.",
        "Stop.",
        "Close.",
        "Save.",
        "Copy.",
        "Paste.",
        "Cut.",
        "Delete.",
        "Enter.",
        "Return.",
        "Escape.",
        // Command words embedded in ordinary English sentences
        "Please scroll down to section three.",
        "Scroll down a bit.",
        "Scroll down a little.",
        "Can you scroll down?",
        "Scroll up to the chart.",
        "We should scroll to the top of the file.",
        "Let's go back.",
        "Don't go back.",
        "We can go back later.",
        "Go back to the previous slide.",
        "I'll go back tomorrow.",
        "Let's go forward with plan B.",
        "Moving forward on this.",
        "Go forward two steps.",
        "Please reload page two.",
        "Try to refresh the page.",
        "Open the next tab.",
        "Check the previous tab.",
        "The next tab has the numbers.",
        "Please select all items.",
        "Select all of them.",
        "Zoom in on the logo.",
        "Can we zoom out a little?",
        "Turn the page down.",
        "Put that page up on the wall.",
        "Go back and check the logs.",
        "Scroll down, then click save.",
        // Everyday short French replies and phrases
        "Oui.",
        "Non.",
        "D'accord.",
        "Ça marche.",
        "C'est bon.",
        "Très bien.",
        "Parfait.",
        "Merci.",
        "Merci beaucoup.",
        "De rien.",
        "Bonjour.",
        "Bonsoir.",
        "Salut.",
        "À demain.",
        "À tout de suite.",
        "À bientôt.",
        "J'arrive.",
        "Je regarde.",
        "Je vérifie.",
        "Un instant.",
        "Pas de souci.",
        "Bien reçu.",
        "C'est fait.",
        "C'est noté.",
        "Tout va bien.",
        "Retour.",
        "Suivant.",
        "Précédent.",
        "Descendre.",
        "Monter.",
        "Remonter.",
        "En haut.",
        "En bas.",
        "Annuler.",
        "Actualiser.",
        "Recharger.",
        "Zoom.",
        "Onglet.",
        // Command words embedded in ordinary French sentences
        "Tu peux défiler vers le bas ?",
        "Il faut faire défiler vers le bas pour voir la suite.",
        "Descendre la page jusqu'au tableau.",
        "On peut remonter la page un peu.",
        "Il faudrait revenir en arrière sur ce point.",
        "On ne peut pas revenir en arrière.",
        "Je dois revenir en arrière.",
        "Pas de retour en arrière possible.",
        "Voir la page précédente.",
        "Regarde sur la page suivante.",
        "On passe à la page suivante.",
        "Peux-tu actualiser la page ?",
        "Pense à recharger la page.",
        "Ouvre l'onglet suivant.",
        "C'est dans l'onglet précédent.",
        "Il faut tout sélectionner dans la liste.",
        "Tu peux sélectionner tout le dossier.",
        "J'ai tout sélectionné dans la liste.",
        "Tout sélectionné, on peut envoyer ?",
        "Il a actualisé la page hier.",
        "Le défilé vers le bas de la ville.",
        "Fais un zoom avant sur le graphique.",
        "Un petit zoom arrière serait mieux.",
        "Aller en haut de la page deux.",
        "Aller en bas de la page de garde.",
    ];

    let mut failures = Vec::new();
    for &text in CORPUS {
        for language in ["auto", "en", "fr"] {
            if let Some(command) = match_command(text, language) {
                failures.push(format!("{text:?} ({language}) triggered {command:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn run_command_executes_and_claims_output_boundary() {
    let operation = ProcessingOperation::new(OperationId(1));
    let mut sent_to = None;
    let outcome = run_command(
        &operation,
        || Some(42),
        |pid| {
            sent_to = Some(pid);
            Ok(())
        },
    );
    assert_eq!(outcome, CommandOutcome::Executed);
    assert_eq!(sent_to, Some(42));
    // Once executed, a late cancel cannot roll back the claimed boundary.
    assert!(!operation.cancel());
}

#[test]
fn run_command_skips_when_already_cancelled() {
    let operation = ProcessingOperation::new(OperationId(2));
    assert!(operation.cancel());
    let mut sent = false;
    let outcome = run_command(
        &operation,
        || Some(42),
        |_| {
            sent = true;
            Ok(())
        },
    );
    assert_eq!(outcome, CommandOutcome::Cancelled);
    assert!(!sent);
}

#[test]
fn run_command_reports_missing_target_without_sending() {
    let operation = ProcessingOperation::new(OperationId(3));
    let mut sent = false;
    let outcome = run_command(
        &operation,
        || None,
        |_| {
            sent = true;
            Ok(())
        },
    );
    assert_eq!(outcome, CommandOutcome::NoTarget);
    assert!(!sent);
}

#[test]
fn run_command_propagates_send_failure() {
    let operation = ProcessingOperation::new(OperationId(4));
    let outcome = run_command(
        &operation,
        || Some(99),
        |_| Err("target window gone".to_string()),
    );
    assert_eq!(
        outcome,
        CommandOutcome::Failed("target window gone".to_string())
    );
}
