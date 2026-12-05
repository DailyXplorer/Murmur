//! Short standalone voice commands (English and French) that act on the
//! frontmost application instead of pasting text.
//!
//! Only a complete dictation of a few words that exactly matches a known
//! command is intercepted, before AI cleanup, paste, and History.

use crate::operation::ProcessingOperation;
use tauri::AppHandle;
use tokio::sync::oneshot;

/// The frontmost-app actions a standalone voice command can trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceCommand {
    ScrollDown,
    ScrollUp,
    ScrollToTop,
    ScrollToBottom,
    GoBack,
    GoForward,
    ReloadPage,
    NextTab,
    PreviousTab,
    SelectAll,
    ZoomIn,
    ZoomOut,
}

/// Result of attempting to run an intercepted voice command.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CommandOutcome {
    /// The command keystrokes were posted to the frontmost target.
    Executed,
    /// The operation was cancelled before execution crossed the output boundary.
    Cancelled,
    /// No external frontmost application was available to receive the command.
    NoTarget,
    /// Sending the command events failed.
    Failed(String),
}

const MIN_COMMAND_WORDS: usize = 2;
const MAX_COMMAND_WORDS: usize = 6;

const EN_COMMANDS: &[(&str, VoiceCommand)] = &[
    ("scroll down", VoiceCommand::ScrollDown),
    ("page down", VoiceCommand::ScrollDown),
    ("scroll up", VoiceCommand::ScrollUp),
    ("page up", VoiceCommand::ScrollUp),
    ("scroll to top", VoiceCommand::ScrollToTop),
    ("scroll to the top", VoiceCommand::ScrollToTop),
    ("scroll to bottom", VoiceCommand::ScrollToBottom),
    ("scroll to the bottom", VoiceCommand::ScrollToBottom),
    ("go back", VoiceCommand::GoBack),
    ("navigate back", VoiceCommand::GoBack),
    ("go forward", VoiceCommand::GoForward),
    ("navigate forward", VoiceCommand::GoForward),
    ("reload page", VoiceCommand::ReloadPage),
    ("refresh page", VoiceCommand::ReloadPage),
    ("next tab", VoiceCommand::NextTab),
    ("previous tab", VoiceCommand::PreviousTab),
    ("select all", VoiceCommand::SelectAll),
    ("zoom in", VoiceCommand::ZoomIn),
    ("zoom out", VoiceCommand::ZoomOut),
];

const FR_COMMANDS: &[(&str, VoiceCommand)] = &[
    ("défiler vers le bas", VoiceCommand::ScrollDown),
    ("faire défiler vers le bas", VoiceCommand::ScrollDown),
    ("défile vers le bas", VoiceCommand::ScrollDown),
    ("défilez vers le bas", VoiceCommand::ScrollDown),
    ("défilé vers le bas", VoiceCommand::ScrollDown),
    ("descendre la page", VoiceCommand::ScrollDown),
    ("défiler vers le haut", VoiceCommand::ScrollUp),
    ("faire défiler vers le haut", VoiceCommand::ScrollUp),
    ("défile vers le haut", VoiceCommand::ScrollUp),
    ("défilez vers le haut", VoiceCommand::ScrollUp),
    ("défilé vers le haut", VoiceCommand::ScrollUp),
    ("monter la page", VoiceCommand::ScrollUp),
    ("remonter la page", VoiceCommand::ScrollUp),
    ("aller en haut de la page", VoiceCommand::ScrollToTop),
    ("remonter en haut de la page", VoiceCommand::ScrollToTop),
    ("aller en bas de la page", VoiceCommand::ScrollToBottom),
    ("descendre en bas de la page", VoiceCommand::ScrollToBottom),
    ("revenir en arrière", VoiceCommand::GoBack),
    ("retour en arrière", VoiceCommand::GoBack),
    ("page précédente", VoiceCommand::GoBack),
    ("page suivante", VoiceCommand::GoForward),
    ("aller à la page suivante", VoiceCommand::GoForward),
    ("avancer d'une page", VoiceCommand::GoForward),
    ("recharger la page", VoiceCommand::ReloadPage),
    ("rechargez la page", VoiceCommand::ReloadPage),
    ("rechargé la page", VoiceCommand::ReloadPage),
    ("actualiser la page", VoiceCommand::ReloadPage),
    ("actualisez la page", VoiceCommand::ReloadPage),
    ("actualisé la page", VoiceCommand::ReloadPage),
    ("onglet suivant", VoiceCommand::NextTab),
    ("onglet précédent", VoiceCommand::PreviousTab),
    // The local model often hears these as the homophone participle or the
    // imperative; a whole dictation of those words is still the command.
    ("tout sélectionner", VoiceCommand::SelectAll),
    ("tout sélectionné", VoiceCommand::SelectAll),
    ("tout sélectionnée", VoiceCommand::SelectAll),
    ("tout sélectionnés", VoiceCommand::SelectAll),
    ("tout sélectionnez", VoiceCommand::SelectAll),
    ("sélectionner tout", VoiceCommand::SelectAll),
    ("sélectionnez tout", VoiceCommand::SelectAll),
    ("sélectionne tout", VoiceCommand::SelectAll),
    ("zoom avant", VoiceCommand::ZoomIn),
    ("zoom arrière", VoiceCommand::ZoomOut),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LanguageScope {
    English,
    French,
    Both,
    None,
}

fn language_scope(setting: &str) -> LanguageScope {
    let primary = setting.split(['-', '_']).next().unwrap_or_default();
    match primary.to_ascii_lowercase().as_str() {
        "auto" | "" => LanguageScope::Both,
        "en" => LanguageScope::English,
        "fr" => LanguageScope::French,
        _ => LanguageScope::None,
    }
}

fn is_horizontal_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{00a0}' | '\u{202f}')
}

/// Normalizes a candidate command dictation: trims outer whitespace, accepts at
/// most one trailing `.` or `!` (never `?`, ellipses, quotes, or internal
/// punctuation), collapses horizontal spaces, normalizes curly apostrophes, and
/// rejects dictations outside `MIN_COMMAND_WORDS..=MAX_COMMAND_WORDS`.
fn normalize_phrase(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    let without_end = if let Some(prefix) = trimmed.strip_suffix('.') {
        // Reject ellipses like "go back.." or "go back...".
        if prefix.ends_with('.') {
            return None;
        }
        prefix
    } else if let Some(prefix) = trimmed.strip_suffix('!') {
        // Reject emphatic / mixed punctuation like "go back!!" or "go back?!".
        if prefix.ends_with('!') || prefix.ends_with('?') {
            return None;
        }
        prefix
    } else {
        trimmed
    };

    // French engines may insert a narrow no-break space before '!'.
    let without_end = without_end.trim_end_matches(is_horizontal_space);
    if without_end.is_empty() {
        return None;
    }

    if !without_end
        .chars()
        .all(|c| c.is_alphabetic() || is_horizontal_space(c) || matches!(c, '\'' | '\u{2019}'))
    {
        return None;
    }

    let mut words = Vec::with_capacity(MAX_COMMAND_WORDS);
    for token in without_end
        .split(is_horizontal_space)
        .filter(|token| !token.is_empty())
    {
        if words.len() == MAX_COMMAND_WORDS {
            return None;
        }
        words.push(token.to_lowercase().replace('\u{2019}', "'"));
    }

    if words.len() < MIN_COMMAND_WORDS {
        return None;
    }

    Some(words.join(" "))
}

fn lookup(table: &[(&str, VoiceCommand)], phrase: &str) -> Option<VoiceCommand> {
    table
        .iter()
        .find_map(|&(known, command)| (known == phrase).then_some(command))
}

/// Returns the voice command if `text` is a standalone known phrase for
/// `language` (`"auto"` checks both English and French; `"en*"` checks English;
/// `"fr*"` checks French; other languages match nothing).
pub fn match_command(text: &str, language: &str) -> Option<VoiceCommand> {
    let scope = language_scope(language);
    if scope == LanguageScope::None {
        return None;
    }
    let normalized = normalize_phrase(text)?;
    match scope {
        LanguageScope::English => lookup(EN_COMMANDS, &normalized),
        LanguageScope::French => lookup(FR_COMMANDS, &normalized),
        LanguageScope::Both => {
            lookup(EN_COMMANDS, &normalized).or_else(|| lookup(FR_COMMANDS, &normalized))
        }
        LanguageScope::None => None,
    }
}

fn run_command<T, S>(operation: &ProcessingOperation, target: T, send: S) -> CommandOutcome
where
    T: FnOnce() -> Option<i32>,
    S: FnOnce(i32) -> Result<(), String>,
{
    if operation.is_cancelled() {
        return CommandOutcome::Cancelled;
    }
    let Some(pid) = target() else {
        return CommandOutcome::NoTarget;
    };
    let Some(_permit) = operation.try_enter_paste() else {
        return CommandOutcome::Cancelled;
    };
    match send(pid) {
        Ok(()) => CommandOutcome::Executed,
        Err(error) => CommandOutcome::Failed(error),
    }
}

/// Sends `command` to the frontmost external application on the main thread
/// (required on macOS for keyboard-layout lookup and `NSWorkspace` queries).
pub(crate) async fn execute(
    command: VoiceCommand,
    app_handle: AppHandle,
    operation: ProcessingOperation,
) -> CommandOutcome {
    let (sender, receiver) = oneshot::channel();
    let queued = app_handle.run_on_main_thread(move || {
        let outcome = run_command(
            &operation,
            || crate::clipboard::frontmost_target().map(|target| target.pid()),
            |pid| crate::input::send_voice_command_to_pid(pid, command),
        );
        let _ = sender.send(outcome);
    });
    if let Err(error) = queued {
        return CommandOutcome::Failed(format!("failed to schedule voice command: {error}"));
    }
    receiver.await.unwrap_or_else(|_| {
        CommandOutcome::Failed("voice command execution was dropped".to_string())
    })
}

#[cfg(test)]
mod tests;
