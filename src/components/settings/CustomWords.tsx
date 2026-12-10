import React, { useState } from "react";
import { XIcon } from "@phosphor-icons/react/dist/csr/X";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import {
  commands,
  type CustomWordsImportError,
  type CustomWordsImportPreview,
} from "@/bindings";
import { useSettings } from "../../hooks/useSettings";
import { Input } from "../ui/Input";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { SettingContainer } from "../ui/SettingContainer";

interface CustomWordsProps {
  grouped?: boolean;
}

const MAX_CUSTOM_WORDS = 200;

const normalizeCustomWord = (word: string) => word.replace(/\s+/g, " ").trim();

const IMPORT_ERROR_KEYS: Record<CustomWordsImportError, string> = {
  read_failed: "settings.advanced.customWords.import.errors.read_failed",
  too_large: "settings.advanced.customWords.import.errors.too_large",
  invalid_format: "settings.advanced.customWords.import.errors.invalid_format",
  unsupported_version:
    "settings.advanced.customWords.import.errors.unsupported_version",
  too_many_words: "settings.advanced.customWords.import.errors.too_many_words",
  invalid_word: "settings.advanced.customWords.import.errors.invalid_word",
  failed: "settings.advanced.customWords.import.errors.failed",
};

export const CustomWords: React.FC<CustomWordsProps> = React.memo(
  ({ grouped = false }) => {
    const { t } = useTranslation();
    const { getSetting, updateSetting, isUpdating } = useSettings();
    const [newWord, setNewWord] = useState("");
    const [busy, setBusy] = useState<"exporting" | "importing" | null>(null);
    const [importPreview, setImportPreview] =
      useState<CustomWordsImportPreview | null>(null);
    const [applyingImport, setApplyingImport] = useState(false);

    const customWords = getSetting("custom_words") || [];
    const normalizedWord = normalizeCustomWord(newWord);
    const normalizedWordLength = Array.from(normalizedWord).length;
    const updating = isUpdating("custom_words");

    const handleAddWord = async () => {
      if (normalizedWord && normalizedWordLength <= 50) {
        if (customWords.includes(normalizedWord)) {
          toast.error(
            t("settings.advanced.customWords.duplicate", {
              word: normalizedWord,
            }),
          );
          return;
        }
        if (
          customWords.length < MAX_CUSTOM_WORDS &&
          (await updateSetting("custom_words", [
            ...customWords,
            normalizedWord,
          ]))
        ) {
          setNewWord("");
        }
      }
    };

    const handleRemoveWord = (wordToRemove: string) => {
      updateSetting(
        "custom_words",
        customWords.filter((word) => word !== wordToRemove),
      );
    };

    const handleKeyPress = (e: React.KeyboardEvent) => {
      if (e.key === "Enter") {
        e.preventDefault();
        void handleAddWord();
      }
    };

    const handleExport = async (event: React.MouseEvent) => {
      if (event.detail > 1 || busy !== null) return;
      setBusy("exporting");
      try {
        const result = await commands.exportCustomWords();
        if (result.status === "error") {
          toast.error(t("settings.advanced.customWords.export.error"));
          return;
        }
        if (result.data !== null) {
          toast.success(
            t("settings.advanced.customWords.export.done", {
              count: result.data,
            }),
          );
        }
      } catch (error) {
        console.error("Failed to export custom words:", error);
        toast.error(t("settings.advanced.customWords.export.error"));
      } finally {
        setBusy(null);
      }
    };

    const handleImport = async (event: React.MouseEvent) => {
      if (event.detail > 1 || busy !== null) return;
      setBusy("importing");
      try {
        const result = await commands.previewCustomWordsImport(
          t("settings.advanced.customWords.import.filterJson"),
          t("settings.advanced.customWords.import.filterAll"),
        );
        if (result.status === "error") {
          toast.error(
            t(IMPORT_ERROR_KEYS[result.error], { limit: MAX_CUSTOM_WORDS }),
          );
          return;
        }
        const preview = result.data;
        if (!preview) return;

        if (preview.added.length === 0) {
          if (preview.file_word_count === 0) {
            toast.info(t("settings.advanced.customWords.import.empty"));
          } else if (preview.skipped_limit_count > 0) {
            toast.error(
              t("settings.advanced.customWords.import.limitReached", {
                limit: MAX_CUSTOM_WORDS,
              }),
            );
          } else {
            toast.info(t("settings.advanced.customWords.import.allDuplicates"));
          }
          return;
        }

        setImportPreview(preview);
      } catch (error) {
        console.error("Failed to import custom words:", error);
        toast.error(t("settings.advanced.customWords.import.errors.failed"));
      } finally {
        setBusy(null);
      }
    };

    const handleConfirmImport = async () => {
      if (!importPreview || applyingImport) return;
      const existing = new Set(customWords);
      const remaining = Math.max(0, MAX_CUSTOM_WORDS - customWords.length);
      const toAdd = importPreview.added
        .filter((word) => !existing.has(word))
        .slice(0, remaining);

      if (toAdd.length === 0) {
        setImportPreview(null);
        return;
      }

      setApplyingImport(true);
      try {
        const saved = await updateSetting("custom_words", [
          ...customWords,
          ...toAdd,
        ]);
        if (saved) {
          setImportPreview(null);
          toast.success(
            t("settings.advanced.customWords.import.done", {
              count: toAdd.length,
            }),
          );
        } else {
          toast.error(t("settings.advanced.customWords.import.errors.failed"));
        }
      } finally {
        setApplyingImport(false);
      }
    };

    return (
      <>
        <SettingContainer
          title={t("settings.advanced.customWords.title")}
          description={t("settings.advanced.customWords.description")}
          grouped={grouped}
          layout="stacked"
        >
          <div className="flex flex-col gap-2">
            <div className="flex items-center gap-2">
              <Input
                type="text"
                className="min-w-0 flex-1"
                value={newWord}
                onChange={(e) => setNewWord(e.target.value)}
                onKeyDown={handleKeyPress}
                placeholder={t("settings.advanced.customWords.placeholder")}
                disabled={updating}
              />
              <Button
                onClick={() => void handleAddWord()}
                disabled={
                  !normalizedWord ||
                  normalizedWordLength > 50 ||
                  customWords.length >= MAX_CUSTOM_WORDS ||
                  updating
                }
                className="shrink-0"
              >
                {t("settings.advanced.customWords.add")}
              </Button>
            </div>
            <div className="flex flex-wrap items-center justify-end gap-2">
              <Button
                onClick={(event) => void handleImport(event)}
                disabled={busy !== null || updating}
              >
                {t("settings.advanced.customWords.import.button")}
              </Button>
              <Button
                onClick={(event) => void handleExport(event)}
                disabled={customWords.length === 0 || busy !== null || updating}
              >
                {t("settings.advanced.customWords.export.button")}
              </Button>
            </div>
          </div>
        </SettingContainer>
        {customWords.length > 0 && (
          <div
            className={`px-4 py-3 ${grouped ? "" : "rounded-[var(--radius-container)] border border-[var(--color-border)]"}`}
          >
            <div className="flex flex-wrap justify-start gap-1.5">
              {customWords.map((word) => (
                // Drawn like an Astryx token: the whole chip removes the
                // word, so it stays one button with one accessible name.
                <button
                  key={word}
                  type="button"
                  // The next chip slides in under the rest of a double
                  // click, which would remove that word too.
                  onClick={(event) => {
                    if (event.detail <= 1) handleRemoveWord(word);
                  }}
                  disabled={updating}
                  className="inline-flex h-7 max-w-full min-w-0 cursor-pointer items-center gap-1.5 rounded-[var(--radius-element)] border border-[var(--color-border)] bg-[var(--color-background-muted)] ps-2.5 pe-2 text-sm font-medium text-[var(--color-text-primary)] transition-colors hover:border-[var(--color-border-emphasized)] hover:bg-[var(--color-overlay-hover)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--focus-outline-color)] disabled:cursor-not-allowed disabled:opacity-50"
                  aria-label={t("settings.advanced.customWords.remove", {
                    word,
                  })}
                  title={word}
                >
                  <span className="min-w-0 truncate">{word}</span>
                  <XIcon
                    className="shrink-0 text-[var(--color-icon-secondary)]"
                    size={12}
                    aria-hidden="true"
                  />
                </button>
              ))}
            </div>
          </div>
        )}
        <Dialog
          open={importPreview !== null}
          onOpenChange={(open) => {
            if (!open && !applyingImport) setImportPreview(null);
          }}
          title={t("settings.advanced.customWords.import.dialog.title")}
          closeLabel={t("common.close")}
          footer={
            <>
              <Button
                variant="secondary"
                disabled={applyingImport}
                onClick={() => setImportPreview(null)}
              >
                {t("meetings.cancel")}
              </Button>
              <Button
                disabled={applyingImport}
                onClick={() => void handleConfirmImport()}
              >
                {t("settings.advanced.customWords.import.dialog.confirm")}
              </Button>
            </>
          }
        >
          {importPreview && (
            <div>
              <p className="text-sm text-text/80">
                {t("settings.advanced.customWords.import.dialog.summary", {
                  count: importPreview.added.length,
                })}
              </p>
              {importPreview.duplicate_count > 0 && (
                <p className="mt-1 text-xs text-mid-gray">
                  {t("settings.advanced.customWords.import.dialog.duplicates", {
                    count: importPreview.duplicate_count,
                  })}
                </p>
              )}
              {importPreview.skipped_limit_count > 0 && (
                <p className="mt-1 text-xs text-mid-gray">
                  {t(
                    "settings.advanced.customWords.import.dialog.skippedLimit",
                    {
                      count: importPreview.skipped_limit_count,
                      limit: MAX_CUSTOM_WORDS,
                    },
                  )}
                </p>
              )}
              <div className="mt-3 max-h-56 overflow-y-auto ax-well p-2">
                <div className="flex flex-wrap gap-1.5">
                  {importPreview.added.map((word) => (
                    <span
                      key={word}
                      className="inline-flex max-w-full items-center ax-well px-2.5 py-1 text-xs font-medium text-text"
                      title={word}
                    >
                      <span className="min-w-0 truncate">{word}</span>
                    </span>
                  ))}
                </div>
              </div>
            </div>
          )}
        </Dialog>
      </>
    );
  },
);
