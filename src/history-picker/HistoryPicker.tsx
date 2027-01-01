import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { MagnifyingGlassIcon } from "@phosphor-icons/react/dist/csr/MagnifyingGlass";
import { StarIcon } from "@phosphor-icons/react/dist/csr/Star";
import { CopyIcon } from "@phosphor-icons/react/dist/csr/Copy";
import { ClipboardTextIcon } from "@phosphor-icons/react/dist/csr/ClipboardText";
import { commands, type HistoryEntry } from "@/bindings";
import { Input } from "@/components/ui/Input";
import { IconButton } from "@/components/ui/IconButton";
import { isWindows } from "@/lib/platform";
import { perLocale } from "@/utils/perLocale";

const LIMIT = 50;
const clockOf = perLocale(
  (locale) =>
    new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" }),
);
const hasRaw = (row?: HistoryEntry) =>
  !!row?.raw_text?.trim() && row.raw_text !== row.transcription_text;

async function entries(query: string): Promise<HistoryEntry[]> {
  if (query) {
    const result = await commands.searchHistory(query);
    if (result.status === "error") throw new Error();
    return result.data.map(({ entry }) => entry);
  }
  const result = await commands.getHistoryEntries(null, LIMIT);
  if (result.status === "error") throw new Error();
  return result.data.entries;
}

export function HistoryPicker() {
  const { t, i18n } = useTranslation();
  const [query, setQuery] = useState("");
  const [rows, setRows] = useState<HistoryEntry[]>([]);
  const [selected, select] = useState(0);
  const [raw, setRaw] = useState(false);
  const [state, setState] = useState<"loading" | "ready" | "error">("loading");
  const input = useRef<HTMLInputElement>(null);
  const closing = useRef(false);
  const active = rows[selected];
  const clock = clockOf(i18n.language);
  useEffect(() => {
    input.current?.focus();
    const focus = () => input.current?.focus();
    window.addEventListener("focus", focus);
    return () => window.removeEventListener("focus", focus);
  }, []);
  useEffect(() => {
    let current = true;
    const timer = window.setTimeout(
      () => {
        void entries(query.trim())
          .then((items) => {
            if (!current) return;
            setRows(
              items
                .filter((entry) => entry.transcription_text.trim())
                .slice(0, LIMIT),
            );
            setState("ready");
          })
          .catch(() => {
            if (current) setState("error");
          });
      },
      query.trim() ? 100 : 0,
    );
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [query]);
  useEffect(() => {
    if (active)
      document
        .getElementById("pick-" + active.id)
        ?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const finish = (entry: HistoryEntry | undefined, copy = false) => {
    if (closing.current) return;
    closing.current = true;
    void commands
      .finishHistoryPick(
        entry?.id ?? null,
        !!entry && entry === active && raw,
        copy,
      )
      .catch(() => {
        closing.current = false;
        setRows([]);
        setState("error");
      });
  };
  const keyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    const copy =
      (isWindows ? event.ctrlKey : event.metaKey) &&
      !event.altKey &&
      !event.getModifierState("AltGraph") &&
      (event.key.toLowerCase() === "c" || event.code === "KeyC");
    if (
      !copy &&
      !["ArrowDown", "ArrowUp", "Enter", "Escape", "Tab"].includes(event.key)
    )
      return;
    event.preventDefault();
    if (event.key === "Escape") {
      finish(undefined);
      return;
    }
    if (!active) return;
    if (copy || event.key === "Enter") {
      finish(active, copy);
      return;
    }
    if (event.key === "Tab") {
      if (hasRaw(active)) setRaw((value) => !value);
      return;
    }
    setRaw(false);
    select((current) =>
      Math.max(
        0,
        Math.min(
          rows.length - 1,
          current + (event.key === "ArrowDown" ? 1 : -1),
        ),
      ),
    );
  };

  return (
    <main
      className="flex h-screen flex-col overflow-hidden bg-background p-3 text-text"
      onMouseDown={(event) => {
        if (event.target !== input.current) event.preventDefault();
      }}
    >
      <div className="relative mb-2">
        <MagnifyingGlassIcon
          aria-hidden
          className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-mid-gray"
          size={18}
        />
        <Input
          ref={input}
          role="combobox"
          aria-expanded
          aria-autocomplete="list"
          aria-controls="dictations"
          aria-activedescendant={active ? "pick-" + active.id : undefined}
          placeholder={t("historyPicker.search")}
          aria-label={t("historyPicker.search")}
          className="w-full pl-10"
          value={query}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => {
            // Return must not paste a result that belongs to a previous query.
            setRows([]);
            select(0);
            setRaw(false);
            setState("loading");
            setQuery(event.target.value);
          }}
          onKeyDown={keyDown}
        />
      </div>
      <div
        className="min-h-0 flex-1 overflow-y-auto"
        id="dictations"
        role="listbox"
        aria-label={t("historyPicker.title")}
        aria-busy={state === "loading"}
      >
        {rows.map((entry, index) => {
          const highlighted = index === selected;
          return (
            <div
              id={"pick-" + entry.id}
              key={entry.id}
              role="option"
              aria-selected={highlighted}
              className={
                "flex cursor-pointer items-center gap-2 rounded-lg px-3 py-2 text-sm " +
                (highlighted
                  ? "bg-background-ui text-[var(--color-on-accent)]"
                  : "hover:bg-mid-gray/10")
              }
              onClick={() => finish(entry)}
            >
              <span className="flex-1 truncate">
                {highlighted && raw ? entry.raw_text : entry.transcription_text}
              </span>
              {entry.saved && (
                <StarIcon
                  weight="fill"
                  aria-label={t("historyPicker.saved")}
                  size={15}
                />
              )}
              <time
                className="shrink-0 text-xs tabular-nums"
                dateTime={new Date(entry.timestamp * 1000).toISOString()}
              >
                {clock.format(entry.timestamp * 1000)}
              </time>
            </div>
          );
        })}
      </div>
      {!active && state !== "loading" && (
        <p role="status" className="m-auto pb-5 text-sm text-mid-gray">
          {t(state === "error" ? "historyPicker.error" : "historyPicker.empty")}
        </p>
      )}
      <div className="mt-2 flex items-center gap-3 border-t border-mid-gray/20 pt-2 text-xs">
        <div className="flex-1 truncate text-mid-gray" aria-live="polite">
          {hasRaw(active) && (
            <button
              className="cursor-pointer hover:underline"
              onClick={() => setRaw(!raw)}
            >
              {t(raw ? "historyPicker.cleaned" : "historyPicker.raw")}
            </button>
          )}
        </div>
        <IconButton
          label={t("historyPicker.copy")}
          disabled={!active}
          onClick={() => finish(active, true)}
        >
          <CopyIcon />
        </IconButton>
        <IconButton
          label={t("historyPicker.paste")}
          disabled={!active}
          onClick={() => finish(active)}
        >
          <ClipboardTextIcon />
        </IconButton>
      </div>
    </main>
  );
}
