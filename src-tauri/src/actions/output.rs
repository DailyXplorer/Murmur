//! Output processing after the speech engine returns text: Chinese script
//! selection, cleanup planning, spoken punctuation fallback, and raw-mode
//! bypass.

use crate::audio_toolkit::text_passes::{self, PassLanguage};
use crate::cleanup::{CleanupOutcome, ProcessedText, PromptContext};
use crate::managers::transcription::ProcessingMode;
use crate::settings::{get_settings, AppSettings, DictationStyle};
use crate::window_names::{ContextReads, WindowContext};
use crate::ProcessingOperation;
use log::info;
use std::future::Future;
use tauri::AppHandle;
use unicode_segmentation::UnicodeSegmentation;

use super::style_for;

/// Converts the Chinese variant, then runs AI cleanup when it is on, a Codex
/// session exists and the dictation is long enough. `window` comes from the
/// window the user dictated into; `pass_language` is the language the text
/// passes ran in. `language` stands in for the language setting when it is
/// given (the language of a kind of app, or of a one-off re-transcription):
/// the Chinese variant and the cleanup's hint follow it.
pub(crate) async fn process_transcription_output_in(
    app: &AppHandle,
    transcription: &str,
    pass_language: Option<PassLanguage>,
    window: WindowContext,
    operation: &ProcessingOperation,
    language: Option<&str>,
) -> ProcessedText {
    let settings = crate::managers::transcription::with_language(get_settings(app), language);
    let final_text =
        crate::chinese_script::in_chosen_script(Some(&settings.selected_language), transcription);

    let available = settings.ai_cleanup_enabled && crate::cleanup::available();
    let plan = cleanup_plan(&settings, available, &final_text, window);
    deliver(
        final_text,
        plan,
        pass_language,
        |text, context| async move { crate::cleanup::clean(text, &context, operation).await },
    )
    .await
}

/// Output for a dictation made with the raw shortcut: no Chinese script
/// conversion, no spoken-punctuation pass, no AI cleanup. Non-empty text is
/// marked `CleanupOutcome::Raw` in history; empty text stays unmarked so
/// history shows the no-speech/retry state.
pub(super) fn raw_output(transcription: String) -> ProcessedText {
    if transcription.trim().is_empty() {
        ProcessedText::unprocessed(transcription)
    } else {
        ProcessedText::raw_dictation(transcription)
    }
}

/// Below this many words, the default cleanup costs more wait than it adds.
pub(super) const SHORT_DICTATION_WORDS: usize = 20;
/// Prompt style structures only requests with enough words to fill sections;
/// shorter dictations fall back to Normal (skipped unless short cleanup is on).
pub(super) const PROMPT_MIN_WORDS: usize = 12;

#[derive(Debug)]
pub(super) enum CleanupPlan {
    Off,
    Short { words: usize },
    Run(PromptContext),
}

/// Runs the plan. Text cleanup did not edit gets the spoken punctuation
/// pass; cleaned text already has its punctuation. Both then get the
/// post-cleanup pass (French typography spacing) before paste.
pub(super) async fn deliver<F, Fut>(
    text: String,
    plan: CleanupPlan,
    pass_language: Option<PassLanguage>,
    clean: F,
) -> ProcessedText
where
    F: FnOnce(String, PromptContext) -> Fut,
    Fut: Future<Output = ProcessedText>,
{
    let processed = match plan {
        CleanupPlan::Off => ProcessedText::unprocessed(text),
        CleanupPlan::Short { words } => {
            info!("AI cleanup skipped: short dictation ({words} words)");
            ProcessedText::short_dictation(text)
        }
        CleanupPlan::Run(context) => clean(text, context).await,
    };
    let Some(language) = pass_language else {
        return processed;
    };
    let cleaned = processed.cleanup == Some(CleanupOutcome::Cleaned);
    let text = if cleaned {
        text_passes::after_cleanup(&processed.text, language)
    } else {
        text_passes::after_cleanup(&text_passes::raw_only(&processed.text, language), language)
    };
    if cleaned {
        ProcessedText { text, ..processed }
    } else {
        ProcessedText {
            raw: text.clone(),
            text,
            ..processed
        }
    }
}

/// What a dictation starting now reads from the frontmost window. Cleanup
/// uses the names, the field and the kind of app; a local model that boosts
/// on-screen terms (`local_boosts`) uses `boost_terms` even when cleanup is
/// off; a language set for a kind of app needs the kind too, with or without
/// cleanup. A raw dictation never runs cleanup or boosting, so it skips window
/// names, boost terms, field excerpts and style lookups and only reads the
/// kind when `category_languages` is set.
pub(super) fn context_reads(
    settings: &AppSettings,
    mode: ProcessingMode,
    local_boosts: bool,
) -> ContextReads {
    match mode {
        ProcessingMode::Raw => ContextReads {
            names: false,
            boost_terms: false,
            field: false,
            kind: !settings.category_languages.is_empty(),
        },
        ProcessingMode::Standard => {
            let on = settings.window_names_enabled;
            let cleanup_reads = on && settings.ai_cleanup_enabled;
            ContextReads {
                names: cleanup_reads,
                boost_terms: on && local_boosts,
                field: cleanup_reads,
                kind: (settings.ai_cleanup_enabled && !settings.category_styles.is_empty())
                    || !settings.category_languages.is_empty(),
            }
        }
    }
}

/// Whether and how to clean `text`. Only a plan that runs carries the
/// context, so nothing read from the window leaves the Mac otherwise.
///
/// A short dictation skips the default cleanup unless the user asked for it
/// (`cleanup_short_dictations`) or chose a transformation cleanup applies:
/// a Formal or Casual style, or Prompt on at least `PROMPT_MIN_WORDS` words
/// (shorter dictations in Prompt style behave as Normal). Vocabulary, window
/// names, the field excerpt, the language hint and whisper mode only help the
/// default cleanup, so they do not keep it.
pub(super) fn cleanup_plan(
    settings: &AppSettings,
    available: bool,
    text: &str,
    window: WindowContext,
) -> CleanupPlan {
    if !(settings.ai_cleanup_enabled && available) {
        return CleanupPlan::Off;
    }
    let Some(style) = style_for(settings, window.kind) else {
        return CleanupPlan::Off;
    };
    let words = text.unicode_words().count();
    let style = if style == DictationStyle::Prompt && words < PROMPT_MIN_WORDS {
        DictationStyle::Normal
    } else {
        style
    };
    let explicit_transform = style != DictationStyle::Normal;
    if (1..SHORT_DICTATION_WORDS).contains(&words)
        && !settings.cleanup_short_dictations
        && !explicit_transform
    {
        return CleanupPlan::Short { words };
    }
    CleanupPlan::Run(cleanup_context(settings, window, style))
}

fn cleanup_context(
    settings: &AppSettings,
    window: WindowContext,
    style: DictationStyle,
) -> PromptContext {
    // The setting may have been turned off while the user was dictating.
    let window = if settings.window_names_enabled {
        window
    } else {
        WindowContext::default()
    };
    PromptContext {
        vocabulary: settings.custom_words.clone(),
        names: window.names,
        field: window.field,
        language: (settings.selected_language != "auto")
            .then(|| settings.selected_language.clone()),
        faint_speech: settings.whisper_mode,
        style,
    }
}
