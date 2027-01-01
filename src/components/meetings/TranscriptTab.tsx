import React, { memo, useLayoutEffect, useMemo, useRef } from "react";
import { useTranslation } from "react-i18next";
import { ClockIcon } from "@phosphor-icons/react/dist/csr/Clock";
import { CopyIcon } from "@phosphor-icons/react/dist/csr/Copy";
import { UserGearIcon } from "@phosphor-icons/react/dist/csr/UserGear";
import { WarningIcon } from "@phosphor-icons/react/dist/csr/Warning";
import { type MeetingDetail } from "@/bindings";
import { useProgressiveCount } from "@/hooks/useProgressiveCount";
import { formatDuration } from "@/lib/meetings/format";
import { speakerColor } from "@/lib/meetings/speakerColors";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import {
  type InitialTextSearch,
  MarkedText,
  TabHeaderBar,
  type TextMarks,
  useTextSearch,
} from "./TabHeaderBar";
import { TranscriptExportMenu } from "./TranscriptExportMenu";
import { useMeetingMarkdown } from "./useMeetingMarkdown";

/** The speaker key of a part that could not be transcribed. */
export const PLACEHOLDER_SPEAKER = "_system";

interface TranscriptTabProps {
  meeting: MeetingDetail;
  /** Opens the rename dialog on this speaker, or on the first when `null`.
   * Keep its identity: every turn takes it. */
  onRenameSpeaker: (key: string | null) => void;
  /** Absent when the meeting cannot be processed again. */
  onRetry?: () => void;
  draft?: React.ReactNode;
  /** The search the tab opens with, its items being the turns. */
  initialSearch?: InitialTextSearch;
  chapter?: number | null;
}

/** What someone said, under their name when someone else spoke before. A 3-hour
 * meeting has well over a thousand: each renders only when it changes. */
const Turn = memo<
  {
    speakerKey: string;
    /** `null` when the turn before is the same person's. */
    name: string | null;
    /** What the name's button does. */
    renameLabel: string | undefined;
    colorIndex: number;
    text: string;
    /** Set on the turn a chapter opens at. */
    chapterRef: React.RefObject<HTMLParagraphElement | null> | undefined;
    onRenameSpeaker: (key: string) => void;
  } & TextMarks
>(function Turn({
  speakerKey,
  name,
  renameLabel,
  colorIndex,
  text,
  chapterRef,
  onRenameSpeaker,
  ...marks
}) {
  return (
    <li>
      {name !== null && (
        <button
          type="button"
          className="mt-3 cursor-pointer rounded-sm text-sm font-medium hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent-text"
          style={{ color: speakerColor(colorIndex) }}
          title={renameLabel}
          onClick={() => onRenameSpeaker(speakerKey)}
        >
          {name}
        </button>
      )}
      <p
        ref={chapterRef}
        tabIndex={chapterRef ? -1 : undefined}
        className="focus-visible:ring-2 focus-visible:ring-accent-text mt-1 w-fit max-w-[85%] select-text whitespace-pre-wrap rounded-xl bg-mid-gray/10 px-3 py-2 text-sm leading-relaxed"
      >
        <MarkedText text={text} {...marks} />
      </p>
    </li>
  );
});

export const TranscriptTab: React.FC<TranscriptTabProps> = ({
  meeting,
  onRenameSpeaker,
  onRetry,
  draft,
  initialSearch,
  chapter,
}) => {
  const target = useRef<HTMLParagraphElement>(null);
  // Wait until this tab has mounted. Later meeting updates must not steal focus.
  useLayoutEffect(() => {
    if (chapter == null) return;
    target.current?.focus({ preventScroll: true });
    target.current?.scrollIntoView({ block: "center" });
  }, [chapter]);
  const { t } = useTranslation();
  const { copy, exportTranscript } = useMeetingMarkdown(
    meeting.id,
    "transcript",
  );

  // Once for each speaker, not for each of their turns: translating the label
  // takes longer than drawing the turn.
  const speakers = useMemo(
    () =>
      new Map(
        meeting.speakers.map((speaker) => [
          speaker.key,
          {
            ...speaker,
            renameLabel: t("meetings.transcript.renameSpeaker", {
              name: speaker.name,
            }),
          },
        ]),
      ),
    [meeting.speakers, t],
  );
  const speaking = useMemo(
    () =>
      new Set(
        meeting.turns
          .map(({ speaker_key }) => speaker_key)
          .filter((key) => key !== PLACEHOLDER_SPEAKER),
      ).size,
    [meeting.turns],
  );
  const texts = useMemo(
    () =>
      meeting.turns.map((turn) =>
        turn.speaker_key === PLACEHOLDER_SPEAKER ? "" : turn.text,
      ),
    [meeting.turns],
  );
  const search = useTextSearch(texts, initialSearch);
  const drawn = useProgressiveCount(meeting.turns.length, {
    whole: chapter != null || search.searching,
    first: 40,
    step: 120,
  });

  const hasText = meeting.turns.some(
    (turn) => turn.speaker_key !== PLACEHOLDER_SPEAKER,
  );

  return (
    <div className="space-y-3">
      <TabHeaderBar
        search={search}
        icon={<ClockIcon size={15} />}
        label={t("meetings.transcript.header", {
          count: speaking,
          duration: formatDuration(meeting.duration_ms),
        })}
        searchLabel={t("meetings.transcript.search")}
        hasText={hasText}
      >
        <IconButton
          label={t("meetings.transcript.copy")}
          disabled={!hasText}
          onClick={() => void copy()}
        >
          <CopyIcon size={15} aria-hidden="true" />
        </IconButton>
        <TranscriptExportMenu
          disabled={!hasText}
          onExport={(format) => void exportTranscript(format)}
        />
        <IconButton
          label={t("meetings.transcript.renameSpeakers")}
          disabled={meeting.speakers.length === 0}
          onClick={() => onRenameSpeaker(null)}
        >
          <UserGearIcon size={15} aria-hidden="true" />
        </IconButton>
      </TabHeaderBar>

      {meeting.turns.length === 0 && draft ? (
        draft
      ) : meeting.turns.length === 0 ? (
        <p className="px-1 py-6 text-center text-sm text-mid-gray">
          {meeting.status === "ready" || meeting.status === "failed"
            ? t("meetings.transcript.empty")
            : t("meetings.transcript.pending")}
        </p>
      ) : (
        <ol
          className="space-y-1.5"
          aria-label={t("meetings.view.tabs.transcript")}
        >
          {meeting.turns.slice(0, drawn).map((turn, index) => {
            if (turn.speaker_key === PLACEHOLDER_SPEAKER) {
              return (
                <li
                  key={index}
                  className="my-3 flex items-center gap-3 rounded-xl border border-dashed border-mid-gray/30 px-3 py-2 text-sm text-mid-gray"
                >
                  <WarningIcon
                    size={15}
                    className="shrink-0"
                    aria-hidden="true"
                  />
                  <span className="flex-1">
                    {t("meetings.transcript.missingPart", {
                      start: formatDuration(turn.start_ms),
                      end: formatDuration(turn.end_ms),
                    })}
                  </span>
                  {meeting.status === "failed" && onRetry && (
                    <Button size="chip" variant="secondary" onClick={onRetry}>
                      {t("meetings.processing.retry")}
                    </Button>
                  )}
                </li>
              );
            }
            const speaker = speakers.get(turn.speaker_key);
            const name = speaker?.name ?? turn.speaker_key;
            const previous = meeting.turns[index - 1];
            const showName =
              !previous || previous.speaker_key !== turn.speaker_key;
            return (
              <Turn
                key={index}
                speakerKey={turn.speaker_key}
                name={showName ? name : null}
                renameLabel={
                  showName
                    ? (speaker?.renameLabel ??
                      t("meetings.transcript.renameSpeaker", { name }))
                    : undefined
                }
                colorIndex={speaker?.color_index ?? 0}
                text={turn.text}
                chapterRef={index === chapter ? target : undefined}
                onRenameSpeaker={onRenameSpeaker}
                {...search.marksOf(index)}
              />
            );
          })}
        </ol>
      )}
    </div>
  );
};
