//! Export and import custom words as a small versioned JSON file, so a user
//! can move their vocabulary between a Mac and a PC without cloud sync.

use crate::durable;
use crate::meetings::{open_panel, save_panel};
use crate::settings::{self, MAX_CUSTOM_WORDS, MAX_CUSTOM_WORD_CHARS};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

/// The only schema version this build reads and writes.
const CURRENT_VERSION: u32 = 1;
/// The name the save dialog suggests.
const DEFAULT_FILE_NAME: &str = "murmur-custom-words.json";
/// Extensions offered by the open dialog.
const JSON_EXTENSIONS: &[&str] = &["json"];
/// Ceiling on the imported file size: 200 words of 50 four-byte characters
/// plus JSON punctuation fits comfortably inside 64 KiB.
const MAX_FILE_BYTES: usize = 64 * 1024;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct CustomWordsFile {
    version: u32,
    words: Vec<String>,
}

/// Read-only header peek used after a strict parse failure so a newer schema
/// that adds top-level fields still reports `UnsupportedVersion`.
#[derive(Deserialize)]
struct VersionHeader {
    version: u32,
}

/// What importing a file will change, shown to the user before merging.
#[derive(Serialize, Debug, Clone, PartialEq, Eq, Type)]
pub struct CustomWordsImportPreview {
    /// New words that will be added, in file order, capped to the remaining
    /// room up to `MAX_CUSTOM_WORDS`.
    pub added: Vec<String>,
    /// Unique words from the file already present in the current list.
    pub duplicate_count: u32,
    /// Unique new words from the file that do not fit within the word limit.
    pub skipped_limit_count: u32,
    /// Total unique words parsed from the file.
    pub file_word_count: u32,
}

/// Why a custom words file could not be imported.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq, Type)]
#[serde(rename_all = "snake_case")]
pub enum CustomWordsImportError {
    ReadFailed,
    TooLarge,
    InvalidFormat,
    UnsupportedVersion,
    TooManyWords,
    InvalidWord,
    Failed,
}

fn normalize_word(word: &str) -> String {
    word.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Serializes `words` into the versioned JSON export format with a trailing
/// newline.
pub(crate) fn serialize_custom_words(words: &[String]) -> Result<String, String> {
    let payload = CustomWordsFile {
        version: CURRENT_VERSION,
        words: words.to_vec(),
    };
    let mut json = serde_json::to_string_pretty(&payload)
        .map_err(|error| format!("Cannot serialize custom words: {error}"))?;
    json.push('\n');
    Ok(json)
}

/// Writes `words` atomically to `path` in the versioned JSON format.
pub(crate) fn write_custom_words_file(path: &Path, words: &[String]) -> Result<(), String> {
    let json = serialize_custom_words(words)?;
    durable::write(path, json.as_bytes())
        .map_err(|error| format!("Cannot save custom words: {error}"))
}

/// Strictly parses a custom words file from raw bytes, enforcing size, schema,
/// version, count, and per-word limits. Returns unique normalized words in
/// their file order.
pub(crate) fn parse_custom_words_bytes(
    bytes: &[u8],
) -> Result<Vec<String>, CustomWordsImportError> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(CustomWordsImportError::TooLarge);
    }

    let file = match serde_json::from_slice::<CustomWordsFile>(bytes) {
        Ok(file) => {
            if file.version != CURRENT_VERSION {
                return Err(CustomWordsImportError::UnsupportedVersion);
            }
            file
        }
        Err(_) => {
            if let Ok(header) = serde_json::from_slice::<VersionHeader>(bytes) {
                if header.version != CURRENT_VERSION {
                    return Err(CustomWordsImportError::UnsupportedVersion);
                }
            }
            return Err(CustomWordsImportError::InvalidFormat);
        }
    };

    if file.words.len() > MAX_CUSTOM_WORDS {
        return Err(CustomWordsImportError::TooManyWords);
    }

    let mut unique = Vec::with_capacity(file.words.len());
    let mut seen = HashSet::with_capacity(file.words.len());
    for raw in &file.words {
        if raw.chars().any(char::is_control) {
            return Err(CustomWordsImportError::InvalidWord);
        }
        let normalized = normalize_word(raw);
        if normalized.is_empty() || normalized.chars().count() > MAX_CUSTOM_WORD_CHARS {
            return Err(CustomWordsImportError::InvalidWord);
        }
        if seen.insert(normalized.clone()) {
            unique.push(normalized);
        }
    }

    Ok(unique)
}

/// Reads and strictly parses a custom words file from disk, bounding both
/// metadata and actual bytes read to `MAX_FILE_BYTES`.
pub(crate) fn read_custom_words_file(path: &Path) -> Result<Vec<String>, CustomWordsImportError> {
    let file = File::open(path).map_err(|_| CustomWordsImportError::ReadFailed)?;
    let metadata = file
        .metadata()
        .map_err(|_| CustomWordsImportError::ReadFailed)?;
    if !metadata.is_file() {
        return Err(CustomWordsImportError::ReadFailed);
    }
    if metadata.len() > MAX_FILE_BYTES as u64 {
        return Err(CustomWordsImportError::TooLarge);
    }

    let mut bytes = Vec::with_capacity((metadata.len() as usize).min(MAX_FILE_BYTES + 1));
    file.take((MAX_FILE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| CustomWordsImportError::ReadFailed)?;
    parse_custom_words_bytes(&bytes)
}

/// Computes what importing `incoming` into `existing` will add without
/// duplicates and without exceeding `MAX_CUSTOM_WORDS`.
pub(crate) fn plan_import(existing: &[String], incoming: &[String]) -> CustomWordsImportPreview {
    let existing_set: HashSet<&str> = existing.iter().map(String::as_str).collect();
    let remaining = MAX_CUSTOM_WORDS.saturating_sub(existing.len());
    let mut added = Vec::new();
    let mut duplicate_count: u32 = 0;
    let mut skipped_limit_count: u32 = 0;

    for word in incoming {
        if existing_set.contains(word.as_str()) {
            duplicate_count = duplicate_count.saturating_add(1);
        } else if added.len() < remaining {
            added.push(word.clone());
        } else {
            skipped_limit_count = skipped_limit_count.saturating_add(1);
        }
    }

    CustomWordsImportPreview {
        added,
        duplicate_count,
        skipped_limit_count,
        file_word_count: u32::try_from(incoming.len()).unwrap_or(u32::MAX),
    }
}

/// Asks where to save the custom words JSON file and writes it atomically.
/// Returns the number of exported words, or `None` when the user cancels.
#[tauri::command]
#[specta::specta]
pub async fn export_custom_words(app: AppHandle) -> Result<Option<u32>, String> {
    let words = settings::get_settings(&app).custom_words;
    let count = u32::try_from(words.len()).unwrap_or(u32::MAX);

    let (sender, receiver) = tokio::sync::oneshot::channel::<Option<PathBuf>>();
    app.run_on_main_thread(move || {
        let _ = sender.send(save_panel::ask_save_path(DEFAULT_FILE_NAME));
    })
    .map_err(|error| format!("Cannot show the save dialog: {error}"))?;

    let Some(path) = receiver
        .await
        .map_err(|_| "The save dialog closed unexpectedly".to_string())?
    else {
        return Ok(None);
    };

    tauri::async_runtime::spawn_blocking(move || {
        write_custom_words_file(&path, &words).map(|()| Some(count))
    })
    .await
    .map_err(|error| format!("Export task failed: {error}"))?
}

/// Asks which JSON file to import, strictly parses it, and returns what will
/// be added against the current custom words without modifying settings.
/// Returns `None` when the user cancels the dialog.
#[tauri::command]
#[specta::specta]
pub async fn preview_custom_words_import(
    app: AppHandle,
    json_label: String,
    all_label: String,
) -> Result<Option<CustomWordsImportPreview>, CustomWordsImportError> {
    let (sender, receiver) = tokio::sync::oneshot::channel::<Option<PathBuf>>();
    app.run_on_main_thread(move || {
        let _ = sender.send(open_panel::ask_open_path(
            JSON_EXTENSIONS,
            &json_label,
            &all_label,
        ));
    })
    .map_err(|_| CustomWordsImportError::Failed)?;

    let Some(path) = receiver.await.map_err(|_| CustomWordsImportError::Failed)? else {
        return Ok(None);
    };

    let incoming = tauri::async_runtime::spawn_blocking(move || read_custom_words_file(&path))
        .await
        .map_err(|_| CustomWordsImportError::Failed)??;

    let existing = settings::get_settings(&app).custom_words;
    Ok(Some(plan_import(&existing, &incoming)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn round_trip_preserves_custom_words_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("murmur-custom-words.json");
        let words = vec![
            "Murmur".to_string(),
            "Parakeet Ultra".to_string(),
            "café".to_string(),
            "Tauri".to_string(),
        ];

        write_custom_words_file(&path, &words).unwrap();
        let imported = read_custom_words_file(&path).unwrap();
        assert_eq!(imported, words);

        let preview = plan_import(&[], &imported);
        assert_eq!(
            preview,
            CustomWordsImportPreview {
                added: words,
                duplicate_count: 0,
                skipped_limit_count: 0,
                file_word_count: 4,
            }
        );
    }

    #[test]
    fn exported_json_has_expected_versioned_shape() {
        let json = serialize_custom_words(&["Murmur".to_string()]).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            parsed,
            serde_json::json!({
                "version": 1,
                "words": ["Murmur"]
            })
        );
        assert!(json.ends_with('\n'));
    }

    #[test]
    fn plan_import_merges_without_duplicates_and_respects_order() {
        let existing = vec!["Murmur".to_string(), "Tauri".to_string()];
        let incoming = vec![
            "Tauri".to_string(),
            "Codex".to_string(),
            "Murmur".to_string(),
            "Playwright".to_string(),
        ];

        let preview = plan_import(&existing, &incoming);
        assert_eq!(
            preview,
            CustomWordsImportPreview {
                added: vec!["Codex".to_string(), "Playwright".to_string()],
                duplicate_count: 2,
                skipped_limit_count: 0,
                file_word_count: 4,
            }
        );
    }

    #[test]
    fn plan_import_caps_added_words_at_max_custom_words() {
        let existing: Vec<String> = (0..MAX_CUSTOM_WORDS - 2)
            .map(|i| format!("existing-{i}"))
            .collect();
        let incoming = vec![
            "existing-0".to_string(),
            "new-1".to_string(),
            "new-2".to_string(),
            "new-3".to_string(),
            "new-4".to_string(),
        ];

        let preview = plan_import(&existing, &incoming);
        assert_eq!(preview.added, vec!["new-1", "new-2"]);
        assert_eq!(preview.duplicate_count, 1);
        assert_eq!(preview.skipped_limit_count, 2);
        assert_eq!(preview.file_word_count, 5);
    }

    #[test]
    fn parser_normalizes_whitespace_and_deduplicates_within_file() {
        let raw = br#"{ "version": 1, "words": ["  Murmur  ", "Parakeet   Ultra", "Murmur"] }"#;
        let words = parse_custom_words_bytes(raw).unwrap();
        assert_eq!(words, vec!["Murmur", "Parakeet Ultra"]);
    }

    #[test]
    fn parser_accepts_empty_word_list() {
        let words = parse_custom_words_bytes(br#"{"version":1,"words":[]}"#).unwrap();
        assert!(words.is_empty());
    }

    #[test]
    fn parser_rejects_unknown_fields_and_wrong_shapes() {
        for bad in [
            b"".as_slice(),
            b"not json",
            b"[]",
            b"[\"Murmur\"]",
            b"{}",
            br#"{"version": 1}"#,
            br#"{"words": ["Murmur"]}"#,
            br#"{"version": "1", "words": []}"#,
            br#"{"version": 1, "words": [123]}"#,
            br#"{"version": 1, "words": [], "extra": true}"#,
            br#"{"version": 1, "words": []} trailing"#,
        ] {
            assert_eq!(
                parse_custom_words_bytes(bad),
                Err(CustomWordsImportError::InvalidFormat),
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn parser_rejects_unsupported_versions_even_with_future_fields() {
        for future in [
            br#"{"version": 0, "words": []}"#.as_slice(),
            br#"{"version": 2, "words": []}"#,
            br#"{"version": 2, "words": [], "metadata": {"app": "murmur"}}"#,
        ] {
            assert_eq!(
                parse_custom_words_bytes(future),
                Err(CustomWordsImportError::UnsupportedVersion),
                "{}",
                String::from_utf8_lossy(future)
            );
        }
    }

    #[test]
    fn parser_rejects_oversized_payloads() {
        let big = vec![b' '; MAX_FILE_BYTES + 1];
        assert_eq!(
            parse_custom_words_bytes(&big),
            Err(CustomWordsImportError::TooLarge)
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.json");
        fs::write(&path, &big).unwrap();
        assert_eq!(
            read_custom_words_file(&path),
            Err(CustomWordsImportError::TooLarge)
        );
    }

    #[test]
    fn parser_accepts_maximum_valid_file() {
        let words: Vec<String> = (0..MAX_CUSTOM_WORDS)
            .map(|i| format!("{:0>width$}", i, width = MAX_CUSTOM_WORD_CHARS))
            .collect();
        let json = serialize_custom_words(&words).unwrap();
        assert!(json.len() <= MAX_FILE_BYTES);
        let parsed = parse_custom_words_bytes(json.as_bytes()).unwrap();
        assert_eq!(parsed, words);
    }

    #[test]
    fn parser_rejects_too_many_words() {
        let words: Vec<String> = (0..=MAX_CUSTOM_WORDS).map(|i| format!("w{i}")).collect();
        let json = serde_json::json!({ "version": 1, "words": words }).to_string();
        assert_eq!(
            parse_custom_words_bytes(json.as_bytes()),
            Err(CustomWordsImportError::TooManyWords)
        );
    }

    #[test]
    fn parser_rejects_invalid_words() {
        let too_long = "x".repeat(MAX_CUSTOM_WORD_CHARS + 1);
        for word in [
            "",
            "   ",
            "line\nbreak",
            "tab\there",
            "null\0byte",
            &too_long,
        ] {
            let json = serde_json::json!({ "version": 1, "words": [word] }).to_string();
            assert_eq!(
                parse_custom_words_bytes(json.as_bytes()),
                Err(CustomWordsImportError::InvalidWord),
                "word={word:?}"
            );
        }
    }

    #[test]
    fn read_rejects_missing_files_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read_custom_words_file(dir.path()),
            Err(CustomWordsImportError::ReadFailed)
        );
        assert_eq!(
            read_custom_words_file(&dir.path().join("missing.json")),
            Err(CustomWordsImportError::ReadFailed)
        );
    }
}
