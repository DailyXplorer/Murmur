import React, { useCallback, useEffect, useRef, useState } from "react";
import { CaretDownIcon } from "@phosphor-icons/react/dist/csr/CaretDown";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { useLanguageName } from "../../../hooks/useLanguageName";
import {
  SELECTABLE_LANGUAGES,
  supportsLanguageCode,
} from "../../../lib/constants/languages";
import { FloatingPanel } from "../../ui/FloatingPanel";
import { IconButton } from "../../ui/IconButton";
import { DescriptionTooltip } from "../../ui/SettingContainer";

interface RetranscribeMenuProps {
  disabled: boolean;
  meeting?: boolean;
  onPick: (language: string) => void;
}

/** The languages to pick from. Mounted with the open menu only: naming a
 * hundred languages for every row of the history is what made it slow. */
const LanguageOptions: React.FC<{
  /** `null`: every language. */
  supported: string[] | null;
  onPick: (language: string) => void;
}> = ({ supported, onPick }) => {
  const languageName = useLanguageName();
  const languages = SELECTABLE_LANGUAGES.filter(
    (language) =>
      language.value === "auto" ||
      supported === null ||
      supportsLanguageCode(supported, language.value),
  );
  return languages.map((language) => (
    <button
      key={language.value}
      type="button"
      role="option"
      aria-selected={false}
      tabIndex={-1}
      className="ax-menu-item"
      onClick={() => onPick(language.value)}
    >
      <span className="truncate">{languageName(language.value)}</span>
    </button>
  ));
};

/** Dictations follow the selected engine. Meetings can use any Codex language. */
export const RetranscribeMenu: React.FC<RetranscribeMenuProps> = ({
  disabled,
  meeting = false,
  onPick,
}) => {
  const { t } = useTranslation();
  const title = meeting
    ? t("meetings.audio.language")
    : t("settings.history.retranscribeMenuTitle");
  const [open, setOpen] = useState(false);
  const [supported, setSupported] = useState<string[] | null>(null);
  const anchorRef = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    if (!open || meeting) return;
    let current = true;
    commands
      .getRetranscribeLanguages()
      .then((languages) => {
        if (current) setSupported(languages);
      })
      .catch((error) => {
        console.error("Failed to read the languages:", error);
        if (current) setSupported(null);
      });
    return () => {
      current = false;
    };
  }, [open, meeting]);

  useEffect(() => {
    if (disabled) setOpen(false);
  }, [disabled]);

  const dismiss = useCallback(() => setOpen(false), []);
  const pick = (language: string) => {
    setOpen(false);
    onPick(language);
  };

  return (
    <>
      <span ref={anchorRef} className="inline-flex">
        <IconButton
          onClick={() => setOpen((isOpen) => !isOpen)}
          disabled={disabled}
          active={open}
          label={meeting ? title : t("settings.history.retranscribeIn")}
          aria-expanded={open}
        >
          <CaretDownIcon size={11} aria-hidden="true" />
        </IconButton>
      </span>
      <FloatingPanel
        open={open && !disabled}
        anchorRef={anchorRef}
        onDismiss={dismiss}
        focusFirstOptionOnOpen={true}
        matchAnchorWidth={false}
        align="end"
        className="flex min-w-[min(220px,calc(100vw_-_16px))] flex-col overflow-hidden ax-popover"
      >
        <div className="flex items-center gap-0.5 border-b border-[var(--color-border)] ps-3 pe-1">
          <h4 className="min-w-0 flex-1 truncate text-sm font-medium">
            {title}
          </h4>
          <DescriptionTooltip
            description={
              meeting
                ? t("meetings.audio.languageInfo")
                : t("settings.history.retranscribeMenuInfo")
            }
            position="bottom"
          />
        </div>
        <div
          role="listbox"
          aria-label={title}
          className="min-h-0 flex-1 overflow-y-auto p-1"
        >
          <LanguageOptions supported={supported} onPick={pick} />
        </div>
      </FloatingPanel>
    </>
  );
};
