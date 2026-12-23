import React, { useCallback, useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { ArrowCounterClockwiseIcon } from "@phosphor-icons/react/dist/csr/ArrowCounterClockwise";
import { CheckIcon } from "@phosphor-icons/react/dist/csr/Check";
import { CopyIcon } from "@phosphor-icons/react/dist/csr/Copy";
import { StarIcon } from "@phosphor-icons/react/dist/csr/Star";
import { TrashIcon } from "@phosphor-icons/react/dist/csr/Trash";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import {
  commands,
  events,
  type HistoryEntry,
  type HistoryHit,
  type HistoryUpdatePayload,
} from "@/bindings";
import { formatDateTime } from "@/utils/dateFormat";
import { useSearch } from "../../../hooks/useSearch";
import { Highlighted, SearchField } from "../../shared";
import { AudioPlayer, AudioPlayerGroup } from "../../ui/AudioPlayer";
import { Button } from "../../ui/Button";
import { FailureLine } from "../../ui/FailureLine";
import { IconButton, IconToolbar } from "../../ui/IconButton";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { SettingsPage } from "../../ui/SettingsPage";
import { ClearHistory } from "../ClearHistory";
import { HistoryLimit } from "../HistoryLimit";
import { RecordingRetentionPeriodSelector } from "../RecordingRetentionPeriod";
import { EngineLabel } from "./EngineLabel";
import { HistoryVersions } from "./HistoryVersions";
import { RetranscribeMenu } from "./RetranscribeMenu";

const PAGE_SIZE = 30;

interface PendingHistoryEntry {
  entry: HistoryEntry;
  revision: number;
  /** A new dictation, not a change to one that may be further down. */
  added: boolean;
}

const addHistoryEntry = (
  entries: HistoryEntry[],
  entry: HistoryEntry,
): HistoryEntry[] => [
  entry,
  ...entries.filter((existingEntry) => existingEntry.id !== entry.id),
];

/**
 * The list with `entry`'s new data. An entry that is not in it (a search found
 * it) is older than the last one loaded, and comes with its own page: put in
 * now, at either end, it would be out of order or make the next page skip rows.
 */
const updateHistoryEntry = (
  entries: HistoryEntry[],
  entry: HistoryEntry,
): HistoryEntry[] =>
  entries.map((existingEntry) =>
    existingEntry.id === entry.id ? entry : existingEntry,
  );

const mergeHistoryPage = ({
  currentEntries,
  pageEntries,
  isFirstPage,
  pendingEntries,
}: {
  currentEntries: HistoryEntry[];
  pageEntries: HistoryEntry[];
  isFirstPage: boolean;
  pendingEntries: PendingHistoryEntry[];
}): HistoryEntry[] => {
  const pendingEntriesById = new Map(
    pendingEntries.map(({ entry }) => [entry.id, entry]),
  );
  const pageEntryIds = new Set(pageEntries.map((entry) => entry.id));
  const pendingEntriesOutsidePage = pendingEntries
    .filter(({ entry, added }) => added && !pageEntryIds.has(entry.id))
    .sort((left, right) => right.revision - left.revision)
    .map(({ entry }) => entry);
  const pageEntriesWithPendingUpdates = pageEntries.map(
    (entry) => pendingEntriesById.get(entry.id) ?? entry,
  );

  if (isFirstPage) {
    return [...pendingEntriesOutsidePage, ...pageEntriesWithPendingUpdates];
  }

  const mergedEntries: HistoryEntry[] = [];
  const seenEntryIds = new Set<number>();
  for (const entry of [
    ...currentEntries,
    ...pendingEntriesOutsidePage,
    ...pageEntriesWithPendingUpdates,
  ]) {
    if (seenEntryIds.has(entry.id)) {
      continue;
    }

    seenEntryIds.add(entry.id);
    mergedEntries.push(pendingEntriesById.get(entry.id) ?? entry);
  }

  return mergedEntries;
};

/** The hits with `entry`'s new data. A changed text loses its marks. */
const withEntry = (hits: HistoryHit[], entry: HistoryEntry): HistoryHit[] =>
  hits.map((hit) =>
    hit.entry.id !== entry.id
      ? hit
      : {
          entry,
          ranges:
            entry.transcription_text === hit.entry.transcription_text
              ? hit.ranges
              : [],
        },
  );

const withoutEntry = (hits: HistoryHit[], id: number) =>
  hits.filter((hit) => hit.entry.id !== id);

const stopHistoryUpdateListener = async (stopListening: () => void) => {
  try {
    await stopListening();
  } catch (error) {
    console.error("Failed to stop history update listener:", error);
  }
};

export const HistorySettings: React.FC = () => {
  const { t } = useTranslation();
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadFailed, setLoadFailed] = useState(false);
  const [hasMore, setHasMore] = useState(true);
  const [historyListenerReady, setHistoryListenerReady] = useState(false);
  const [hasQueuedFirstPageRefresh, setHasQueuedFirstPageRefresh] =
    useState(false);
  const jumpingToPreferences = useRef(false);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const entriesRef = useRef<HistoryEntry[]>([]);
  const loadingRef = useRef(false);
  const historyEventRevisionRef = useRef(0);
  const activeHistoryRequestRevisionRef = useRef<number | null>(null);
  const queuedFirstPageRefreshRef = useRef(false);
  const pendingHistoryEntriesByIdRef = useRef<Map<number, PendingHistoryEntry>>(
    new Map(),
  );
  const deletedDuringRequestIdsRef = useRef<Set<number>>(new Set());
  const [query, setQuery] = useState("");
  const {
    state: search,
    updateHits,
    refresh: searchAgain,
  } = useSearch(query, commands.searchHistory);
  const searching = search.status !== "idle";

  // Keep ref in sync for use in IntersectionObserver callback
  useEffect(() => {
    entriesRef.current = entries;
  }, [entries]);

  const loadPage = useCallback(async (cursor?: number) => {
    const isFirstPage = cursor === undefined;
    if (loadingRef.current) {
      if (isFirstPage) {
        queuedFirstPageRefreshRef.current = true;
      }
      return;
    }
    loadingRef.current = true;
    const requestRevision = historyEventRevisionRef.current;
    activeHistoryRequestRevisionRef.current = requestRevision;
    pendingHistoryEntriesByIdRef.current.clear();

    if (isFirstPage) setLoading(true);

    try {
      const result = await commands.getHistoryEntries(
        cursor ?? null,
        PAGE_SIZE,
      );
      if (isFirstPage) setLoadFailed(result.status !== "ok");
      if (result.status === "ok") {
        const newEntries = result.data.entries.filter(
          (entry) => !deletedDuringRequestIdsRef.current.has(entry.id),
        );
        const { has_more } = result.data;
        const pendingEntries = Array.from(
          pendingHistoryEntriesByIdRef.current.values(),
        ).filter(({ revision }) => revision > requestRevision);
        setEntries((prev) =>
          mergeHistoryPage({
            currentEntries: prev,
            pageEntries: newEntries,
            isFirstPage,
            pendingEntries,
          }),
        );
        setHasMore(has_more);
      }
    } catch (error) {
      console.error("Failed to load history entries:", error);
      if (isFirstPage) setLoadFailed(true);
    } finally {
      setLoading(false);
      loadingRef.current = false;
      if (activeHistoryRequestRevisionRef.current === requestRevision) {
        activeHistoryRequestRevisionRef.current = null;
        pendingHistoryEntriesByIdRef.current.clear();
        deletedDuringRequestIdsRef.current.clear();
      }
      if (queuedFirstPageRefreshRef.current) {
        queuedFirstPageRefreshRef.current = false;
        setHasQueuedFirstPageRefresh(true);
      }
    }
  }, []);

  useEffect(() => {
    if (historyListenerReady) {
      void loadPage();
    }
  }, [historyListenerReady, loadPage]);

  useEffect(() => {
    if (!hasQueuedFirstPageRefresh) return;

    setHasQueuedFirstPageRefresh(false);
    void loadPage();
  }, [hasQueuedFirstPageRefresh, loadPage]);

  useEffect(() => {
    if (loading) return;

    const sentinel = sentinelRef.current;
    if (!sentinel || !hasMore || searching) return;

    const observer = new IntersectionObserver(
      (observerEntries) => {
        const first = observerEntries[0];
        // A jump can expose the sentinel just above preferences. Skip only
        // that crossing so scrolling back through the list still paginates,
        // even if keyboard focus stayed on a preference.
        if (first.isIntersecting && jumpingToPreferences.current) {
          jumpingToPreferences.current = false;
          return;
        }
        if (first.isIntersecting) {
          const lastEntry = entriesRef.current[entriesRef.current.length - 1];
          if (lastEntry) {
            loadPage(lastEntry.id);
          }
        }
      },
      { threshold: 0 },
    );

    observer.observe(sentinel);
    return () => {
      observer.disconnect();
      jumpingToPreferences.current = false;
    };
  }, [loading, hasMore, searching, loadPage]);

  useEffect(() => {
    let disposed = false;
    const unlisten = events.historyUpdatePayload
      .listen((event) => {
        const payload: HistoryUpdatePayload = event.payload;
        if (payload.action === "added") {
          const revision = historyEventRevisionRef.current + 1;
          historyEventRevisionRef.current = revision;
          if (activeHistoryRequestRevisionRef.current !== null) {
            pendingHistoryEntriesByIdRef.current.set(payload.entry.id, {
              entry: payload.entry,
              revision,
              added: true,
            });
          }
          setEntries((prev) => addHistoryEntry(prev, payload.entry));
        } else if (payload.action === "updated") {
          const revision = historyEventRevisionRef.current + 1;
          historyEventRevisionRef.current = revision;
          if (activeHistoryRequestRevisionRef.current !== null) {
            const pending = pendingHistoryEntriesByIdRef.current;
            pending.set(payload.entry.id, {
              entry: payload.entry,
              revision,
              added: pending.get(payload.entry.id)?.added ?? false,
            });
          }
          setEntries((prev) => updateHistoryEntry(prev, payload.entry));
          updateHits((hits) => withEntry(hits, payload.entry));
        } else if (payload.action === "deleted") {
          // Retention deletes rows the page still shows. Removing an id that
          // an optimistic delete already removed changes nothing.
          pendingHistoryEntriesByIdRef.current.delete(payload.id);
          if (activeHistoryRequestRevisionRef.current !== null) {
            deletedDuringRequestIdsRef.current.add(payload.id);
          }
          setEntries((prev) =>
            prev.filter((existingEntry) => existingEntry.id !== payload.id),
          );
          updateHits((hits) => withoutEntry(hits, payload.id));
        } else if (payload.action === "cleared") {
          // Every row that was not starred is gone, and so is whatever a
          // request still in flight may bring from before the clear. The
          // starred rows stay; the first page is read again (once that
          // request ends) so the list and "has more" match the database.
          historyEventRevisionRef.current += 1;
          pendingHistoryEntriesByIdRef.current.clear();
          if (activeHistoryRequestRevisionRef.current !== null) {
            queuedFirstPageRefreshRef.current = true;
          } else {
            setHasQueuedFirstPageRefresh(true);
          }
          setEntries((prev) => prev.filter((entry) => entry.saved));
          updateHits((hits) => hits.filter((hit) => hit.entry.saved));
        }
        // "toggled" is handled by optimistic updates only, so we
        // intentionally ignore it here to avoid double-mutation.
      })
      .then((stopListening) => {
        if (disposed) {
          void stopHistoryUpdateListener(stopListening);
          return undefined;
        }

        setHistoryListenerReady(true);
        return stopListening;
      })
      .catch((error) => {
        console.error("Failed to listen for history updates:", error);
        if (!disposed) {
          setHistoryListenerReady(true);
        }
        return undefined;
      });

    return () => {
      disposed = true;
      void unlisten.then((stopListening) => {
        if (stopListening) {
          return stopHistoryUpdateListener(stopListening);
        }
      });
    };
  }, [updateHits]);

  const flipSaved = (id: number) => {
    setEntries((prev) =>
      prev.map((e) => (e.id === id ? { ...e, saved: !e.saved } : e)),
    );
    updateHits((hits) =>
      hits.map((hit) =>
        hit.entry.id === id
          ? { ...hit, entry: { ...hit.entry, saved: !hit.entry.saved } }
          : hit,
      ),
    );
  };

  const toggleSaved = async (id: number) => {
    flipSaved(id);
    try {
      const result = await commands.toggleHistoryEntrySaved(id);
      if (result.status !== "ok") {
        flipSaved(id);
      }
    } catch (error) {
      console.error("Failed to toggle saved status:", error);
      flipSaved(id);
    }
  };

  const copyToClipboard = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch (error) {
      console.error("Failed to copy to clipboard:", error);
    }
  };

  const getAudioUrl = useCallback(async (id: number) => {
    try {
      const result = await commands.getAudioFilePath(id);
      if (result.status === "ok") {
        return convertFileSrc(result.data, "asset");
      }
      return null;
    } catch (error) {
      console.error("Failed to get audio file path:", error);
      return null;
    }
  }, []);

  const deleteAudioEntry = async (id: number) => {
    setEntries((prev) => prev.filter((e) => e.id !== id));
    updateHits((hits) => withoutEntry(hits, id));
    try {
      const result = await commands.deleteHistoryEntry(id);
      if (result.status !== "ok") {
        throw new Error(String(result.error));
      }
    } catch (error) {
      // The entry comes back, in the list and in a search still open.
      void loadPage();
      searchAgain();
      throw error;
    }
  };

  const retryHistoryEntry = async (
    id: number,
    language: string | null,
  ): Promise<HistoryEntry> => {
    const result = await commands.retryHistoryEntryTranscription(id, language);
    if (result.status !== "ok") {
      throw new Error(String(result.error));
    }
    setEntries((prev) => updateHistoryEntry(prev, result.data));
    updateHits((hits) => withEntry(hits, result.data));
    return result.data;
  };

  const restoreHistoryVersion = async (
    id: number,
    versionId: number,
  ): Promise<void> => {
    const result = await commands.restoreHistoryVersion(id, versionId);
    if (result.status !== "ok") {
      throw new Error(String(result.error));
    }
    setEntries((prev) => updateHistoryEntry(prev, result.data));
    updateHits((hits) => withEntry(hits, result.data));
  };

  const openRecordingsFolder = async () => {
    try {
      const result = await commands.openRecordingsFolder();
      if (result.status !== "ok") {
        throw new Error(String(result.error));
      }
    } catch (error) {
      console.error("Failed to open recordings folder:", error);
    }
  };

  const rows = (
    shown: { entry: HistoryEntry; ranges?: [number, number][] }[],
  ) => (
    <AudioPlayerGroup>
      <div className="divide-y divide-[var(--settings-divider)]">
        {shown.map(({ entry, ranges }) => (
          <HistoryEntryComponent
            key={entry.id}
            entry={entry}
            highlight={ranges}
            onToggleSaved={() => toggleSaved(entry.id)}
            onCopyText={() => copyToClipboard(entry.transcription_text)}
            copyText={copyToClipboard}
            getAudioUrl={getAudioUrl}
            deleteAudio={deleteAudioEntry}
            retryTranscription={retryHistoryEntry}
            restoreVersion={restoreHistoryVersion}
          />
        ))}
      </div>
    </AudioPlayerGroup>
  );

  let content: React.ReactNode;

  if (search.status === "error") {
    content = (
      <div className="py-3 text-center text-text/60">{t("search.failed")}</div>
    );
  } else if (search.status !== "idle" && search.hits.length > 0) {
    content = rows(search.hits);
  } else if (search.status !== "idle") {
    content = (
      <div className="py-3 text-center text-text/60">
        {search.status === "loading"
          ? t("settings.history.loading")
          : t("search.noResults", { query: query.trim() })}
      </div>
    );
  } else if (loading) {
    content = (
      <div className="py-3 text-center text-text/60">
        {t("settings.history.loading")}
      </div>
    );
  } else if (entries.length === 0 && loadFailed) {
    content = (
      <FailureLine
        className="py-2"
        message={t("settings.history.loadError")}
        action={
          <Button onClick={() => void loadPage()}>
            {t("settings.history.retry")}
          </Button>
        }
      />
    );
  } else if (entries.length === 0) {
    content = (
      <div className="py-3 text-center text-text/60">
        {t("settings.history.empty")}
      </div>
    );
  } else {
    content = rows(entries.map((entry) => ({ entry })));
  }

  return (
    <SettingsPage
      label={t("sidebar.history")}
      listLoading={loading}
      onPreferencesJump={() => {
        jumpingToPreferences.current = sentinelRef.current !== null;
      }}
      preferences={
        <SettingsGroup title={t("settings.preferences")}>
          <HistoryLimit grouped={true} />
          <RecordingRetentionPeriodSelector grouped={true} />
          <ClearHistory grouped={true} />
        </SettingsGroup>
      }
    >
      <SettingsGroup
        title={t("settings.history.title")}
        action={
          <Button onClick={openRecordingsFolder}>
            {t("settings.history.openFolder")}
          </Button>
        }
      >
        {(entries.length > 0 || query !== "") && (
          <div className="py-3">
            <SearchField
              value={query}
              onChange={setQuery}
              placeholder={t("search.placeholder.history")}
            />
          </div>
        )}
        {content}
      </SettingsGroup>

      {!loading && hasMore && entries.length > 0 && !searching && (
        <div ref={sentinelRef} className="h-1" />
      )}
    </SettingsPage>
  );
};

interface HistoryEntryProps {
  entry: HistoryEntry;
  /** Search matches to mark in the transcription. */
  highlight?: [number, number][];
  onToggleSaved: () => void;
  onCopyText: () => void;
  copyText: (text: string) => Promise<void>;
  getAudioUrl: (id: number) => Promise<string | null>;
  deleteAudio: (id: number) => Promise<void>;
  /** `language` is for this run only: "auto", a code, or null for the setting. */
  retryTranscription: (
    id: number,
    language: string | null,
  ) => Promise<HistoryEntry>;
  restoreVersion: (id: number, versionId: number) => Promise<void>;
}

// Error strings returned by retry_history_entry_transcription.
const RECORDING_UNAVAILABLE_ERROR = "Recording unavailable";
const NO_SPEECH_ERROR = "Recording contains no speech";

const HistoryEntryComponent: React.FC<HistoryEntryProps> = ({
  entry,
  highlight,
  onToggleSaved,
  onCopyText,
  copyText,
  getAudioUrl,
  deleteAudio,
  retryTranscription,
  restoreVersion,
}) => {
  const { t, i18n } = useTranslation();
  const [showCopied, setShowCopied] = useState(false);
  const [retrying, setRetrying] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [showOriginal, setShowOriginal] = useState(false);

  const hasTranscription = entry.transcription_text.trim().length > 0;
  const original = entry.cleanup === "cleaned" ? entry.raw_text : null;
  const hasRecording = entry.file_name.length > 0;

  const handleLoadAudio = useCallback(
    () => getAudioUrl(entry.id),
    [getAudioUrl, entry.id],
  );

  const handleCopyText = () => {
    if (!hasTranscription) {
      return;
    }

    onCopyText();
    setShowCopied(true);
    setTimeout(() => setShowCopied(false), 2000);
  };

  // The next entry's trash takes this one's place as soon as it is gone, so
  // the rest of a double click would delete that entry too.
  const handleDeleteEntry = async (event: React.MouseEvent) => {
    if (event.detail > 1) return;
    try {
      await deleteAudio(entry.id);
    } catch (error) {
      console.error("Failed to delete entry:", error);
      toast.error(t("settings.history.deleteError"));
    }
  };

  // The target app may have changed since the dictation, so a retry offers
  // Copy instead of pasting.
  const handleRetranscribe = async (language: string | null = null) => {
    try {
      setRetrying(true);
      const updated = await retryTranscription(entry.id, language);
      toast.success(t("settings.history.retrySuccess"), {
        action: {
          label: t("settings.history.copy"),
          onClick: () => void copyText(updated.transcription_text),
        },
      });
    } catch (error) {
      console.error("Failed to re-transcribe:", error);
      const reason = error instanceof Error ? error.message : "";
      toast.error(
        reason === RECORDING_UNAVAILABLE_ERROR
          ? t("settings.history.recordingUnavailable")
          : reason === NO_SPEECH_ERROR
            ? t("settings.history.noSpeech")
            : t("settings.history.retranscribeError"),
      );
    } finally {
      setRetrying(false);
    }
  };

  const handleRestore = async (versionId: number) => {
    try {
      setRestoring(true);
      await restoreVersion(entry.id, versionId);
      toast.success(t("settings.history.restored"));
    } catch (error) {
      console.error("Failed to restore a version:", error);
      toast.error(t("settings.history.restoreError"));
    } finally {
      setRestoring(false);
    }
  };

  const formattedDate = formatDateTime(String(entry.timestamp), i18n.language);
  const transcription = (
    <Highlighted text={entry.transcription_text} ranges={highlight ?? []} />
  );

  return (
    <div className="flex flex-col gap-3 py-3.5">
      <div className="flex justify-between items-center">
        <p className="min-w-0 truncate text-xs font-medium text-mid-gray">
          {formattedDate}
          {hasTranscription && (
            <span className="ms-2 font-normal">
              <EngineLabel engine={entry.engine} />
            </span>
          )}
        </p>
        <IconToolbar>
          <IconButton
            onClick={handleCopyText}
            disabled={!hasTranscription || retrying}
            label={t("settings.history.copyToClipboard")}
          >
            {showCopied ? (
              <CheckIcon size={15} aria-hidden="true" />
            ) : (
              <CopyIcon size={15} aria-hidden="true" />
            )}
          </IconButton>
          <IconButton
            onClick={onToggleSaved}
            disabled={retrying}
            active={entry.saved}
            label={
              entry.saved
                ? t("settings.history.unsave")
                : t("settings.history.save")
            }
          >
            <StarIcon
              size={15}
              weight={entry.saved ? "fill" : "light"}
              aria-hidden="true"
            />
          </IconButton>
          <IconButton
            onClick={() => void handleRetranscribe()}
            disabled={retrying || !hasRecording}
            label={t("settings.history.retranscribe")}
          >
            <ArrowCounterClockwiseIcon
              size={15}
              aria-hidden="true"
              style={
                retrying
                  ? { animation: "spin 1s linear infinite reverse" }
                  : undefined
              }
            />
          </IconButton>
          <RetranscribeMenu
            disabled={retrying || !hasRecording}
            onPick={(language) => void handleRetranscribe(language)}
          />
          <IconButton
            onClick={handleDeleteEntry}
            disabled={retrying}
            label={t("settings.history.delete")}
          >
            <TrashIcon size={15} aria-hidden="true" />
          </IconButton>
        </IconToolbar>
      </div>

      <p
        className={`italic text-sm pb-2 ${
          retrying
            ? ""
            : hasTranscription
              ? "text-text/90 select-text cursor-text whitespace-pre-wrap break-words"
              : "text-text/40"
        }`}
        style={
          retrying
            ? { animation: "transcribe-pulse 3s ease-in-out infinite" }
            : undefined
        }
      >
        {retrying && (
          <style>{`
            @keyframes transcribe-pulse {
              0%, 100% { color: color-mix(in srgb, var(--color-text) 40%, transparent); }
              50% { color: color-mix(in srgb, var(--color-text) 90%, transparent); }
            }
          `}</style>
        )}
        {retrying
          ? t("settings.history.transcribing")
          : hasTranscription
            ? transcription
            : hasRecording
              ? t("settings.history.transcriptionFailed")
              : t("settings.history.noRecording")}
      </p>

      {!retrying && entry.fallback_reason && (
        <p className="-mt-3 text-xs text-text/50">
          {t(`settings.history.fallback.${entry.fallback_reason}`)}
        </p>
      )}
      {!retrying && entry.cleanup === "failed" && (
        <p className="-mt-3 text-xs text-text/50">
          {t("settings.history.cleanupFailed")}
        </p>
      )}
      {!retrying && entry.cleanup === "short_dictation" && (
        <p className="-mt-3 text-xs text-text/50">
          {t("settings.history.shortDictation")}
        </p>
      )}
      {!retrying && entry.cleanup === "raw" && (
        <p className="-mt-3 text-xs text-text/50">
          {t("settings.history.rawDictation")}
        </p>
      )}
      {!retrying && original && (
        <div className="-mt-3 flex flex-col gap-1">
          <button
            type="button"
            className="self-start text-xs text-text/50 underline-offset-2 hover:underline"
            onClick={() => setShowOriginal((shown) => !shown)}
            aria-expanded={showOriginal}
          >
            {showOriginal
              ? t("settings.history.hideOriginal")
              : t("settings.history.showOriginal")}
          </button>
          {showOriginal && (
            <p className="select-text cursor-text whitespace-pre-wrap break-words text-xs text-text/60">
              {original}
            </p>
          )}
        </div>
      )}
      {!hasTranscription && hasRecording && !retrying && (
        <div className="flex items-center gap-1">
          <Button onClick={() => void handleRetranscribe()}>
            {t("settings.history.retry")}
          </Button>
          <RetranscribeMenu
            disabled={retrying}
            onPick={(language) => void handleRetranscribe(language)}
          />
        </div>
      )}
      {!retrying && (
        <HistoryVersions
          entryId={entry.id}
          count={entry.version_count}
          currentText={entry.transcription_text}
          disabled={restoring}
          copyText={copyText}
          restore={(versionId) => handleRestore(versionId)}
        />
      )}

      <AudioPlayer onLoadRequest={handleLoadAudio} className="w-full" />
    </div>
  );
};
