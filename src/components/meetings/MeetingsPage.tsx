import React, { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { TrashIcon } from "@phosphor-icons/react/dist/csr/Trash";
import {
  commands,
  events,
  type ImportError,
  type MeetingCaptureMode,
  type MeetingHit,
  type MeetingImport,
  type MeetingListItem,
  type MeetingRuntime,
  type MeetingStatus,
  type AnalysisSupport,
  type SystemAudioSupport,
  type OpenTarget,
} from "@/bindings";
import { formatDuration, formatMeetingDate } from "@/lib/meetings/format";
import { findMatches } from "@/lib/meetings/search";
import { isWindows } from "@/lib/platform";
import { MeetingCalendar } from "./MeetingCalendar";
import { LiveMeetingView } from "./LiveMeetingView";
import { MeetingView } from "./MeetingView";
import { SpeakerModels } from "./SpeakerModels";
import type { InitialTextSearch } from "./TabHeaderBar";
import { useLocalModel } from "../../hooks/useLocalModel";
import { useNow } from "../../hooks/useNow";
import { type SearchState, useSearch } from "../../hooks/useSearch";
import { Highlighted, SearchField } from "../shared";
import { useSettings } from "../../hooks/useSettings";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { Dropdown } from "../ui/Dropdown";
import { IconButton } from "../ui/IconButton";
import { SettingContainer } from "../ui/SettingContainer";
import { SettingsGroup } from "../ui/SettingsGroup";
import { SettingsPage } from "../ui/SettingsPage";
import { ShortcutInput } from "../settings/ShortcutInput";

const PAGE_SIZE = 50;

const IMPORT_ERROR_KEYS: Record<ImportError, string> = {
  disabled: "meetings.import.errors.disabled",
  busy: "meetings.import.errors.busy",
  unreadable: "meetings.import.errors.unreadable",
  unsupported: "meetings.import.errors.unsupported",
  empty: "meetings.import.errors.empty",
  too_long: "meetings.import.errors.too_long",
  corrupt: "meetings.import.errors.corrupt",
  low_disk: "meetings.import.errors.low_disk",
  failed: "meetings.import.errors.failed",
};

/** The audio import being asked for or under way. `asking`: the file dialog
 * is open, so the backend has not started yet. */
type ImportState = "asking" | MeetingImport | null;

const importPercent = (fraction: number) =>
  Math.min(100, Math.max(0, Math.floor(fraction * 100)));

const STATUS_KEYS: Record<MeetingStatus, string> = {
  recording: "meetings.status.recording",
  interrupted: "meetings.status.interrupted",
  processing: "meetings.status.processing",
  ready: "meetings.status.ready",
  failed: "meetings.status.failed",
};

/**
 * What the transcript search opens with. It looks for the query as one
 * phrase, while the meeting search matches each word on its own: when the
 * phrase is not in the matching passage, the first word marked there is.
 */
const transcriptQuery = (hit: MeetingHit, query: string) => {
  // Quotes are search syntax; the transcript search reads them as text.
  const typed = query.replace(/"/g, "").trim();
  // Transcript passages come after the summary's.
  const passage =
    hit.first_turn_seq === null
      ? undefined
      : hit.snippets[hit.snippets.length - 1];
  const first = passage?.ranges[0];
  if (!passage || !first || findMatches(passage.text, typed).length > 0) {
    return typed;
  }
  return passage.text.slice(first[0], first[1]);
};

interface Opened {
  id: number;
  /** The meeting is recording: it opens in the live view. */
  live: boolean;
  initialSearch?: InitialTextSearch;
}

export interface MeetingOpenRequest {
  target: OpenTarget;
}

const openedFromTarget = (target: OpenTarget): Opened | null =>
  target === "meetings" ? null : { id: target.meeting, live: false };

/** `listening`, whatever came of it: a page that cannot hear the events still
 * shows the current state. */
const settled = (listening: Promise<unknown>) =>
  listening.catch((error: unknown) => {
    console.error("Failed to listen to the meetings' events:", error);
  });

const reportOpened = (id: number | null) => {
  void commands.reportOpenedMeeting(id).catch((error: unknown) => {
    console.warn("Failed to report the opened meeting:", error);
  });
};

export const MeetingsPage: React.FC<{
  openRequest?: MeetingOpenRequest | null;
}> = ({ openRequest }) => {
  const [opened, setOpened] = useState<Opened | null>(() =>
    openRequest ? openedFromTarget(openRequest.target) : null,
  );
  const stopped = useCallback(
    () => setOpened((current) => current && { ...current, live: false }),
    [],
  );
  // Here rather than in the list, so Back returns to the same results.
  const [query, setQuery] = useState("");
  useEffect(() => {
    if (!openRequest) return;
    setOpened(openedFromTarget(openRequest.target));
    setQuery("");
  }, [openRequest]);
  const openedId = opened?.id ?? null;
  useEffect(() => {
    reportOpened(openedId);
    return () => reportOpened(null);
  }, [openedId]);
  const search = useSearch(query, commands.searchMeetings);
  const { refresh } = search;
  useEffect(() => {
    const updated = events.meetingsUpdated.listen(refresh);
    return () => void updated.then((stop) => stop());
  }, [refresh]);
  if (opened === null) {
    return (
      <MeetingsList
        onOpen={(id, live) => setOpened({ id, live })}
        onOpenHit={(hit) =>
          setOpened({
            id: hit.id,
            live: false,
            initialSearch: {
              query: transcriptQuery(hit, query),
              item: hit.first_turn_seq,
            },
          })
        }
        query={query}
        onQueryChange={setQuery}
        search={search.state}
      />
    );
  }
  const back = () => {
    setOpened(null);
    refresh();
  };
  return opened.live ? (
    <LiveMeetingView id={opened.id} onBack={back} onStopped={stopped} />
  ) : (
    <MeetingView
      key={opened.id}
      id={opened.id}
      initialSearch={opened.initialSearch}
      onBack={back}
    />
  );
};

interface MeetingsListProps {
  onOpen: (id: number, live: boolean) => void;
  onOpenHit: (hit: MeetingHit) => void;
  query: string;
  onQueryChange: (query: string) => void;
  search: SearchState<MeetingHit>;
}

const MeetingsList: React.FC<MeetingsListProps> = ({
  onOpen,
  onOpenHit,
  query,
  onQueryChange,
  search,
}) => {
  const { t, i18n } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const [runtime, setRuntime] = useState<MeetingRuntime>({ state: "idle" });
  const [systemAudio, setSystemAudio] =
    useState<SystemAudioSupport>("available");
  const [analysis, setAnalysis] = useState<AnalysisSupport | null>(null);
  const [meetings, setMeetings] = useState<MeetingListItem[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [importing, setImporting] = useState<ImportState>(null);
  /** The meeting the Discard dialog was opened for. */
  const [discardId, setDiscardId] = useState<number | null>(null);
  const [pendingDelete, setPendingDelete] = useState<MeetingListItem | null>(
    null,
  );
  const requestRef = useRef(0);
  const models = useLocalModel();
  const recording = runtime.state === "recording";
  // The dialog closes by itself once its meeting stops some other way.
  const confirmDiscard =
    discardId !== null && recording && runtime.id === discardId;

  /** Rows the list shows: a page, plus one per Show More. */
  const shownRef = useRef(PAGE_SIZE);

  /** Loads the newest `count` meetings, page by page. Every load builds
   * the whole list, so the latest one can replace whatever came before. */
  const loadMeetings = useCallback(
    async (count: number) => {
      const request = ++requestRef.current;
      shownRef.current = count;
      try {
        const rows: MeetingListItem[] = [];
        let more = true;
        while (more && rows.length < count) {
          const result = await commands.getMeetings(
            rows[rows.length - 1]?.id ?? null,
            PAGE_SIZE,
          );
          if (request !== requestRef.current) return;
          if (result.status === "error") throw new Error(result.error);
          rows.push(...result.data.meetings);
          more = result.data.has_more && result.data.meetings.length > 0;
        }
        setMeetings(rows);
        setHasMore(more);
      } catch (error) {
        console.error("Failed to load meetings:", error);
        toast.error(t("meetings.loadError"));
      } finally {
        if (request === requestRef.current) setLoading(false);
      }
    },
    [t],
  );

  useEffect(() => {
    let disposed = false;
    // Each state is read once its listener is in place, and an answer older
    // than an event is dropped: no change falls in between.
    let heardState = false;
    let heardImport = false;
    void commands.getMeetingCapabilities().then((capabilities) => {
      if (disposed) return;
      setSystemAudio(capabilities.system_audio);
      setAnalysis(capabilities.analysis);
    });
    const importChanged = events.meetingImportChanged.listen((event) => {
      heardImport = true;
      // The backend ending the import is not the end of the dialog: the
      // button's own handler clears `asking` when its call returns.
      setImporting((state) =>
        event.payload === null && state === "asking" ? state : event.payload,
      );
    });
    void settled(importChanged)
      .then(() => commands.getMeetingImport())
      .then((current) => {
        if (disposed || heardImport) return;
        setImporting((state) => state ?? current);
      });
    const unlisten = events.meetingStateChanged.listen((event) => {
      heardState = true;
      const next = event.payload;
      setRuntime(next);
      // A meeting that stopped takes its dialog with it: the next meeting
      // may get the same id.
      setDiscardId((id) =>
        next.state === "recording" && next.id === id ? id : null,
      );
      void loadMeetings(shownRef.current);
    });
    void settled(unlisten)
      .then(() => commands.getMeetingRuntime())
      .then((current) => {
        if (!disposed && !heardState) setRuntime(current);
      });
    const updated = events.meetingsUpdated.listen(() => {
      void loadMeetings(shownRef.current);
    });
    void settled(updated).then(() => {
      if (!disposed) void loadMeetings(PAGE_SIZE);
    });
    return () => {
      disposed = true;
      void unlisten.then((stop) => stop());
      void updated.then((stop) => stop());
      void importChanged.then((stop) => stop());
    };
  }, [loadMeetings]);

  const importAudio = async (event: React.MouseEvent) => {
    if (event.detail > 1) return;
    setImporting("asking");
    try {
      const result = await commands.importMeetingAudio(
        t("meetings.import.filterAudio"),
        t("meetings.import.filterAll"),
      );
      if (result.status === "error" && result.error === "busy") {
        // Another window's import is running: show it, do not clear it.
        setImporting(await commands.getMeetingImport());
        toast.error(t(IMPORT_ERROR_KEYS.busy));
      } else if (result.status === "error") {
        toast.error(t(IMPORT_ERROR_KEYS[result.error]));
      }
    } catch (error) {
      console.error("Audio import failed:", error);
      toast.error(t(IMPORT_ERROR_KEYS.failed));
    } finally {
      // Only the dialog's own state: an import that is running stays shown.
      setImporting((state) => (state === "asking" ? null : state));
    }
  };

  // Start and Stop swap places as soon as the meeting changes state, so the
  // rest of a double click would undo the first one.
  const run = async (
    event: React.MouseEvent,
    action: () => Promise<{ status: "ok" } | { status: "error" }>,
    errorKey: string,
  ) => {
    if (event.detail > 1) return;
    setBusy(true);
    try {
      const result = await action();
      if (result.status === "error") toast.error(t(errorKey));
    } catch (error) {
      console.error("Meeting action failed:", error);
      toast.error(t(errorKey));
    } finally {
      setBusy(false);
    }
  };

  const deleteMeeting = async (meeting: MeetingListItem) => {
    setPendingDelete(null);
    // A load already on its way may still hold the meeting: drop its answer.
    // The backend announces the delete, which loads the list again.
    requestRef.current += 1;
    setMeetings((current) => current.filter(({ id }) => id !== meeting.id));
    try {
      const result = await commands.deleteMeeting(meeting.id);
      if (result.status === "error") throw new Error(result.error);
    } catch (error) {
      console.error("Failed to delete meeting:", error);
      toast.error(t("meetings.deleteError"));
      void loadMeetings(shownRef.current);
    }
  };

  const systemAudioAvailable = systemAudio === "available";
  const captureMode: MeetingCaptureMode = systemAudioAvailable
    ? (getSetting("meeting_capture_mode") ?? "both")
    : "mic_only";
  const captureOptions = (["both", "system_only", "mic_only"] as const).map(
    (value) => ({ value, label: t(`meetings.captureMode.options.${value}`) }),
  );

  return (
    <SettingsPage label={t("sidebar.meetings")}>
      <SettingsGroup title={t("meetings.recording.title")}>
        <RecordingRow startedAt={recording ? runtime.started_at_ms : null}>
          <div className="flex justify-end gap-2">
            {recording ? (
              <>
                {/* Opens a deletion: the accent button, even in a row
                    (AGENTS.md, "UI rules"). */}
                <Button
                  variant="default"
                  disabled={busy}
                  onClick={(event) => {
                    if (event.detail <= 1) setDiscardId(runtime.id);
                  }}
                >
                  {t("meetings.discard")}
                </Button>
                {/* Stop and Start are the page's main action, filled even
                    inside a settings row. */}
                <Button
                  variant="default"
                  disabled={busy}
                  onClick={(event) =>
                    void run(event, commands.stopMeeting, "meetings.stopError")
                  }
                >
                  {t("meetings.stop")}
                </Button>
              </>
            ) : (
              <Button
                variant="default"
                disabled={busy}
                onClick={(event) =>
                  void run(event, commands.startMeeting, "meetings.startError")
                }
              >
                {t("meetings.start")}
              </Button>
            )}
          </div>
        </RecordingRow>
        <SettingContainer
          title={
            importing !== null && importing !== "asking"
              ? t("meetings.import.active", {
                  name: importing.file_name,
                  percent: importPercent(importing.fraction),
                })
              : t("meetings.import.title")
          }
          description={t("meetings.import.description")}
          grouped={true}
          detail={
            importing !== null &&
            importing !== "asking" && (
              <div
                role="progressbar"
                aria-label={t("meetings.import.title")}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={importPercent(importing.fraction)}
                className="mt-1 mb-1.5 h-1.5 overflow-hidden rounded-full bg-mid-gray/20"
              >
                <div
                  className="h-full rounded-full bg-logo-primary transition-[width] duration-300"
                  style={{ width: `${importPercent(importing.fraction)}%` }}
                />
              </div>
            )
          }
        >
          <div className="flex justify-end gap-2">
            {importing !== null && importing !== "asking" ? (
              <Button onClick={() => void commands.cancelMeetingImport()}>
                {t("meetings.cancel")}
              </Button>
            ) : (
              <Button
                disabled={importing !== null}
                onClick={(event) => void importAudio(event)}
              >
                {t("meetings.import.button")}
              </Button>
            )}
          </div>
        </SettingContainer>
      </SettingsGroup>

      <SettingsGroup title={t("meetings.list.title")}>
        {(meetings.length > 0 || query !== "") && (
          <div className="py-3">
            <SearchField
              value={query}
              onChange={onQueryChange}
              placeholder={t("search.placeholder.meetings")}
            />
          </div>
        )}
        {search.status !== "idle" ? (
          <MeetingHits
            search={search}
            query={query.trim()}
            liveId={recording ? runtime.id : null}
            onOpen={onOpenHit}
          />
        ) : loading ? (
          <div className="py-3 text-center text-text/60">
            {t("common.loading")}
          </div>
        ) : meetings.length === 0 ? (
          <div className="py-3 text-center text-text/60">
            {t("meetings.list.empty")}
          </div>
        ) : (
          <ul className="divide-y divide-[var(--settings-divider)]">
            {meetings.map((meeting) => {
              const date = formatMeetingDate(
                meeting.started_at_ms,
                i18n.language,
              );
              const live =
                runtime.state === "recording" && runtime.id === meeting.id;
              return (
                <li
                  key={meeting.id}
                  className="flex min-h-12 items-center gap-3 py-2.5"
                >
                  <button
                    type="button"
                    onClick={() => onOpen(meeting.id, live)}
                    className="min-w-0 flex-1 cursor-pointer rounded-md text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-text disabled:cursor-default"
                  >
                    <p className="truncate text-sm font-medium">
                      {meeting.title ?? t("meetings.list.untitled", { date })}
                    </p>
                    <p className="mt-0.5 text-xs text-text/60 tabular-nums">
                      {live ? (
                        <LiveDetails meeting={meeting} />
                      ) : (
                        t("meetings.list.details", {
                          duration: formatDuration(meeting.duration_ms),
                          status: t(STATUS_KEYS[meeting.status]),
                        })
                      )}
                    </p>
                  </button>
                  <IconButton
                    disabled={live}
                    label={t("meetings.delete")}
                    onClick={() => setPendingDelete(meeting)}
                  >
                    <TrashIcon size={15} aria-hidden="true" />
                  </IconButton>
                </li>
              );
            })}
          </ul>
        )}
        {hasMore && !loading && search.status === "idle" && (
          <div className="flex justify-center py-2.5">
            <Button
              variant="secondary"
              onClick={() => void loadMeetings(meetings.length + PAGE_SIZE)}
            >
              {t("meetings.list.loadMore")}
            </Button>
          </div>
        )}
      </SettingsGroup>

      <SettingsGroup title={t("settings.recordingSettings")}>
        <ShortcutInput shortcutId="meeting_toggle" grouped={true} />
        <ShortcutInput shortcutId="meeting_paste_new" grouped={true} />
        <SettingContainer
          title={t("meetings.captureMode.title")}
          description={
            systemAudioAvailable
              ? t("meetings.captureMode.description")
              : t("meetings.systemAudioUnavailable")
          }
          grouped={true}
        >
          <Dropdown
            options={captureOptions}
            selectedValue={captureMode}
            onSelect={(value) =>
              updateSetting("meeting_capture_mode", value as MeetingCaptureMode)
            }
            disabled={
              recording ||
              !systemAudioAvailable ||
              isUpdating("meeting_capture_mode")
            }
          />
        </SettingContainer>
        {!isWindows && <MeetingCalendar />}
        {systemAudioAvailable && (
          <SettingContainer
            title={t("meetings.audioScope.title")}
            description={t("meetings.audioScope.description")}
            grouped
          >
            <Dropdown
              options={[
                { value: "all", label: t("meetings.audioScope.all") },
                { value: "call", label: t("meetings.audioScope.call") },
              ]}
              selectedValue={
                getSetting("meeting_call_audio_only") ? "call" : "all"
              }
              onSelect={(value) =>
                updateSetting("meeting_call_audio_only", value === "call")
              }
              disabled={
                recording ||
                captureMode === "mic_only" ||
                isUpdating("meeting_call_audio_only")
              }
            />
          </SettingContainer>
        )}
        {(systemAudioAvailable || isWindows) && (
          <SettingContainer
            title={t("meetings.permission.title")}
            description={t("meetings.permission.description")}
            grouped={true}
          >
            <Button
              onClick={() =>
                void (isWindows
                  ? commands.openMicrophoneSettings()
                  : commands.openSystemAudioPrivacySettings())
              }
            >
              {t("meetings.permission.open")}
            </Button>
          </SettingContainer>
        )}
      </SettingsGroup>

      <SpeakerModels status={models} analysis={analysis} />

      <Dialog
        open={confirmDiscard}
        onOpenChange={(open) => {
          if (!open) setDiscardId(null);
        }}
        title={t("meetings.discardDialog.title")}
        closeLabel={t("common.close")}
        footer={
          <>
            <Button variant="secondary" onClick={() => setDiscardId(null)}>
              {t("meetings.discardDialog.keep")}
            </Button>
            <Button
              variant="destructive"
              onClick={(event) => {
                if (discardId === null) return;
                setDiscardId(null);
                void run(
                  event,
                  () => commands.discardMeeting(discardId),
                  "meetings.stopError",
                );
              }}
            >
              {t("meetings.discard")}
            </Button>
          </>
        }
      >
        <p className="text-sm text-text/80">
          {t("meetings.discardDialog.description")}
        </p>
      </Dialog>

      <Dialog
        open={pendingDelete !== null}
        onOpenChange={(open) => {
          if (!open) setPendingDelete(null);
        }}
        title={t("meetings.deleteDialog.title")}
        closeLabel={t("common.close")}
        footer={
          <>
            <Button variant="secondary" onClick={() => setPendingDelete(null)}>
              {t("meetings.cancel")}
            </Button>
            <Button
              onClick={() => pendingDelete && void deleteMeeting(pendingDelete)}
            >
              {t("meetings.deleteDialog.confirm")}
            </Button>
          </>
        }
      >
        <p className="text-sm text-text/80">
          {t("meetings.deleteDialog.description")}
        </p>
      </Dialog>
    </SettingsPage>
  );
};

// The two clocks of a meeting being recorded keep their second to
// themselves: the page and its list render only when a meeting changes.

/** The row that starts and stops a meeting, its title the time recorded. */
const RecordingRow: React.FC<
  React.PropsWithChildren<{ startedAt: number | null }>
> = ({ startedAt, children }) => {
  const { t } = useTranslation();
  const recording = startedAt !== null;
  const now = useNow(recording);
  return (
    <SettingContainer
      title={
        recording
          ? t("meetings.recording.active", {
              time: formatDuration(now - startedAt),
            })
          : t("meetings.recording.idle")
      }
      description={t("meetings.recording.description")}
      grouped={true}
      controlWidth="fit"
      layout={recording ? "stacked" : "horizontal"}
    >
      {children}
    </SettingContainer>
  );
};

/** The length so far and the status, in the row of the meeting recorded. */
const LiveDetails: React.FC<{ meeting: MeetingListItem }> = ({ meeting }) => {
  const { t } = useTranslation();
  const now = useNow(true);
  return t("meetings.list.details", {
    duration: formatDuration(now - meeting.started_at_ms),
    status: t(STATUS_KEYS[meeting.status]),
  });
};

/** The search's answer in place of the list: one row per meeting. */
const MeetingHits: React.FC<{
  search: Exclude<SearchState<MeetingHit>, { status: "idle" }>;
  query: string;
  /** The meeting being recorded, which cannot be opened yet. */
  liveId: number | null;
  onOpen: (hit: MeetingHit) => void;
}> = ({ search, query, liveId, onOpen }) => {
  const { t, i18n } = useTranslation();
  if (search.status === "error" || search.hits.length === 0) {
    return (
      <div className="py-3 text-center text-text/60">
        {search.status === "error"
          ? t("search.failed")
          : search.status === "loading"
            ? t("common.loading")
            : t("search.noResults", { query })}
      </div>
    );
  }
  return (
    <ul className="divide-y divide-[var(--settings-divider)]">
      {search.hits.map((hit) => {
        const date = formatMeetingDate(hit.started_at_ms, i18n.language);
        const details = t("meetings.list.details", {
          duration: formatDuration(hit.duration_ms),
          status: t(STATUS_KEYS[hit.status]),
        });
        return (
          <li key={hit.id} className="py-2.5">
            <button
              type="button"
              disabled={hit.id === liveId}
              onClick={() => onOpen(hit)}
              className="w-full min-w-0 cursor-pointer rounded-md text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-text disabled:cursor-default"
            >
              <p className="truncate text-sm font-medium">
                {hit.title ? (
                  <Highlighted {...hit.title} />
                ) : (
                  t("meetings.list.untitled", { date })
                )}
              </p>
              <p className="mt-0.5 text-xs text-text/60 tabular-nums">
                {hit.title ? `${date} · ${details}` : details}
              </p>
              {hit.snippets.map((snippet, index) => (
                <p
                  key={index}
                  className="mt-1 line-clamp-2 text-xs text-text/60"
                >
                  <Highlighted {...snippet} />
                </p>
              ))}
            </button>
          </li>
        );
      })}
    </ul>
  );
};
