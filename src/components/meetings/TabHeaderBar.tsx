import React, {
  memo,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { CaretDownIcon } from "@phosphor-icons/react/dist/csr/CaretDown";
import { CaretUpIcon } from "@phosphor-icons/react/dist/csr/CaretUp";
import { MagnifyingGlassIcon } from "@phosphor-icons/react/dist/csr/MagnifyingGlass";
import { XIcon } from "@phosphor-icons/react/dist/csr/X";
import {
  findFoldedMatches,
  findMatches,
  foldText,
} from "@/lib/meetings/search";
import { IconButton, IconToolbar } from "../ui/IconButton";
import { Input } from "../ui/Input";

interface Match {
  /** Its place among all the matches. */
  index: number;
  start: number;
  end: number;
}

/** A search to open with: `query`, on its first match at or after `item`. */
export interface InitialTextSearch {
  query: string;
  /** `null` opens it only when the texts hold a match, on the first one. */
  item: number | null;
}

/** Where `initial` opens, or `null` when it stays closed. */
const openingOf = (texts: string[], initial?: InitialTextSearch) => {
  if (!initial) return null;
  const items = texts.flatMap((text, item) =>
    findMatches(text, initial.query).map(() => item),
  );
  if (initial.item === null && items.length === 0) return null;
  const at = items.findIndex((item) => item >= (initial.item ?? 0));
  return { query: initial.query, chosen: Math.max(at, 0) };
};

/** The matches of one text, `undefined` when it has none. Its props stay the
 * same while the search does not change what it shows, so a long transcript
 * only renders the texts that change. */
export interface TextMarks {
  matches: Match[] | undefined;
  /** The index of the current match, or -1 when it is in another text. */
  current: number;
  currentMark: React.RefObject<HTMLElement | null>;
}

/** One text, with its matches marked. */
export const MarkedText = memo<{ text: string } & TextMarks>(
  function MarkedText({ text, matches, current, currentMark }) {
    if (!matches) return text;
    const pieces: React.ReactNode[] = [];
    let at = 0;
    for (const match of matches) {
      pieces.push(text.slice(at, match.start));
      const isCurrent = match.index === current;
      pieces.push(
        <mark
          key={match.index}
          ref={isCurrent ? currentMark : undefined}
          data-current={isCurrent || undefined}
          className={`rounded-sm ${
            isCurrent
              ? "bg-background-ui text-on-accent"
              : "bg-logo-primary/25 text-text"
          }`}
        >
          {text.slice(match.start, match.end)}
        </mark>,
      );
      at = match.end;
    }
    pieces.push(text.slice(at));
    return pieces;
  },
);

/**
 * Search across the texts of a tab, ignoring case and accents. `marksOf`
 * gives a `MarkedText` the matches of one text; the current one scrolls into
 * view.
 */
export const useTextSearch = (texts: string[], initial?: InitialTextSearch) => {
  const [opening] = useState(() => openingOf(texts, initial));
  const [searching, setSearching] = useState(opening !== null);
  const [query, setTypedQuery] = useState(opening?.query ?? "");
  const [chosen, setChosen] = useState(opening?.chosen ?? 0);
  const currentMark = useRef<HTMLElement | null>(null);

  const folded = useMemo(
    () => (searching ? texts.map(foldText) : []),
    [texts, searching],
  );
  const { byItem, count } = useMemo(() => {
    const byItem = new Map<number, Match[]>();
    let count = 0;
    folded.forEach((text, item) => {
      const found = findFoldedMatches(text, query);
      if (found.length === 0) return;
      byItem.set(
        item,
        found.map(([start, end]) => ({ index: count++, start, end })),
      );
    });
    return { byItem, count };
  }, [folded, query]);

  // The text can change under the search and leave fewer matches.
  const current = Math.min(chosen, Math.max(count - 1, 0));
  // The letters typed show at once; the marks of a long transcript follow, and
  // a new letter interrupts them.
  const marks = useDeferredValue(
    useMemo(() => ({ texts, byItem, current }), [texts, byItem, current]),
  );

  const setQuery = (next: string) => {
    setTypedQuery(next);
    setChosen(0);
  };
  useEffect(() => {
    currentMark.current?.scrollIntoView({ block: "center" });
  }, [marks.current, marks.byItem]);

  const step = (by: number) => {
    if (count === 0) return;
    setChosen((current + by + count) % count);
  };

  const close = () => {
    setSearching(false);
    setQuery("");
  };

  const marksOf = (item: number): TextMarks => {
    // Marks still on their way from another text must not cut this one.
    const matches =
      marks.texts[item] === texts[item] ? marks.byItem.get(item) : undefined;
    const holdsCurrent = matches?.some(({ index }) => index === marks.current);
    return {
      matches,
      current: holdsCurrent ? marks.current : -1,
      currentMark,
    };
  };

  return {
    searching,
    open: () => setSearching(true),
    close,
    query,
    setQuery,
    count,
    current,
    step,
    marksOf,
  };
};

export type TextSearch = ReturnType<typeof useTextSearch>;

interface TabHeaderBarProps {
  search: TextSearch;
  icon: React.ReactNode;
  label: string;
  searchLabel: string;
  hasText: boolean;
  /** Copy, export and the other actions of the tab. */
  children: React.ReactNode;
}

/** The bar above a tab: what it holds, or the search field, then actions. */
export const TabHeaderBar: React.FC<TabHeaderBarProps> = ({
  search,
  icon,
  label,
  searchLabel,
  hasText,
  children,
}) => {
  const { t } = useTranslation();
  return (
    <div className="flex min-h-11 items-center gap-2 rounded-xl bg-mid-gray/10 py-1 pl-3 pr-2">
      {search.searching ? (
        <>
          <Input
            autoFocus
            className="h-8 min-w-0 flex-1"
            value={search.query}
            placeholder={t("meetings.transcript.searchPlaceholder")}
            aria-label={searchLabel}
            onChange={(event) => search.setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                search.step(event.shiftKey ? -1 : 1);
              } else if (event.key === "Escape") {
                event.preventDefault();
                search.close();
              }
            }}
          />
          <span
            className="shrink-0 text-xs tabular-nums text-mid-gray"
            aria-live="polite"
          >
            {search.query.trim() === ""
              ? null
              : search.count > 0
                ? t("meetings.transcript.matches", {
                    current: search.current + 1,
                    total: search.count,
                  })
                : t("meetings.transcript.noMatches")}
          </span>
        </>
      ) : (
        <>
          <span className="flex shrink-0 text-mid-gray" aria-hidden="true">
            {icon}
          </span>
          <span className="min-w-0 flex-1 truncate text-xs font-medium text-mid-gray tabular-nums">
            {label}
          </span>
        </>
      )}
      <IconToolbar>
        {search.searching ? (
          <>
            <IconButton
              label={t("meetings.transcript.previousMatch")}
              disabled={search.count === 0}
              onClick={() => search.step(-1)}
            >
              <CaretUpIcon size={15} aria-hidden="true" />
            </IconButton>
            <IconButton
              label={t("meetings.transcript.nextMatch")}
              disabled={search.count === 0}
              onClick={() => search.step(1)}
            >
              <CaretDownIcon size={15} aria-hidden="true" />
            </IconButton>
            <IconButton
              label={t("meetings.transcript.closeSearch")}
              onClick={search.close}
            >
              <XIcon size={15} aria-hidden="true" />
            </IconButton>
          </>
        ) : (
          <IconButton
            label={searchLabel}
            disabled={!hasText}
            onClick={search.open}
          >
            <MagnifyingGlassIcon size={15} aria-hidden="true" />
          </IconButton>
        )}
        {children}
      </IconToolbar>
    </div>
  );
};
