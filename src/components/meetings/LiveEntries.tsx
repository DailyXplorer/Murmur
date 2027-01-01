import React, { memo } from "react";
import { useTranslation } from "react-i18next";
import { type LiveEntry } from "@/bindings";
import { useProgressiveCount } from "@/hooks/useProgressiveCount";
import { speakerColor } from "@/lib/meetings/speakerColors";

export const LIVE_LABEL_KEYS = {
  mic: "meetings.live.you",
  system: "meetings.live.others",
} as const;

/** One sentence, under who said it when that changes. The view adds one every
 * few seconds for hours: those already there are not rendered again. */
const Sentence = memo<{
  text: string;
  /** `null` when the sentence before is from the same side. */
  label: string | null;
  color: string | undefined;
}>(function Sentence({ text, label, color }) {
  return (
    <li>
      {label !== null && (
        <p className="mt-3 text-sm font-medium" style={{ color }}>
          {label}
        </p>
      )}
      <p className="mt-1 w-fit max-w-[85%] select-text whitespace-pre-wrap rounded-xl bg-mid-gray/10 px-3 py-2 text-sm leading-relaxed">
        {text}
      </p>
    </li>
  );
});

export const LiveEntries: React.FC<{
  entries: LiveEntry[];
  muted?: boolean;
}> = ({ entries, muted = false }) => {
  const { t } = useTranslation();
  const drawn = useProgressiveCount(entries.length, {
    whole: false,
    first: 40,
    step: 120,
  });
  return (
    <ol
      className={`space-y-1.5 ${muted ? "text-mid-gray" : ""}`}
      aria-label={t("meetings.live.title")}
    >
      {entries.slice(0, drawn).map((entry, index) => {
        const key = `${entry.source}:${entry.start_ms}:${entry.end_ms}:${entry.kind}:${entry.text}`;
        if (entry.kind === "gap") {
          return (
            <li key={key} className="px-1 py-1 text-sm italic text-mid-gray">
              {t("meetings.live.gap")}
            </li>
          );
        }
        const previous = entries[index - 1];
        const showLabel =
          !previous ||
          previous.kind === "gap" ||
          previous.source !== entry.source;
        return (
          <Sentence
            key={key}
            text={entry.text}
            label={showLabel ? t(LIVE_LABEL_KEYS[entry.source]) : null}
            color={
              muted ? undefined : speakerColor(entry.source === "mic" ? 0 : 1)
            }
          />
        );
      })}
    </ol>
  );
};
