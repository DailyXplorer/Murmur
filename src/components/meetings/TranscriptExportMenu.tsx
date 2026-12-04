import React, { useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { DownloadSimpleIcon } from "@phosphor-icons/react/dist/csr/DownloadSimple";
import { type MeetingTranscriptFormat } from "@/bindings";
import { FloatingPanel } from "../ui/FloatingPanel";
import { IconButton } from "../ui/IconButton";

const FORMATS: ReadonlyArray<MeetingTranscriptFormat> = [
  "markdown",
  "srt",
  "vtt",
];

interface TranscriptExportMenuProps {
  disabled: boolean;
  onExport: (format: MeetingTranscriptFormat) => void;
}

/**
 * Toolbar button that lets the user export a meeting transcript as Markdown,
 * SRT subtitles, or VTT subtitles.
 */
export const TranscriptExportMenu: React.FC<TranscriptExportMenuProps> = ({
  disabled,
  onExport,
}) => {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const anchorRef = useRef<HTMLButtonElement>(null);
  const menuId = useId();
  const isOpen = open && !disabled;

  useEffect(() => {
    if (disabled) setOpen(false);
  }, [disabled]);

  const dismiss = useCallback(() => setOpen(false), []);
  const pick = (format: MeetingTranscriptFormat) => {
    setOpen(false);
    onExport(format);
  };

  return (
    <>
      <IconButton
        ref={anchorRef}
        label={t("meetings.transcript.export")}
        disabled={disabled}
        active={isOpen}
        aria-expanded={isOpen}
        aria-controls={isOpen ? menuId : undefined}
        onClick={() => setOpen((wasOpen) => !wasOpen)}
      >
        <DownloadSimpleIcon size={15} aria-hidden="true" />
      </IconButton>
      <FloatingPanel
        open={isOpen}
        anchorRef={anchorRef}
        onDismiss={dismiss}
        focusFirstOptionOnOpen={true}
        matchAnchorWidth={false}
        align="end"
        className="flex min-w-[160px] flex-col overflow-hidden rounded-md border border-mid-gray/80 bg-background shadow-lg"
      >
        <div
          id={menuId}
          role="listbox"
          aria-label={t("meetings.transcript.export")}
          className="min-h-0 flex-1 overflow-y-auto"
        >
          {FORMATS.map((format, index) => (
            <button
              key={format}
              type="button"
              role="option"
              aria-selected={false}
              tabIndex={index === 0 ? 0 : -1}
              className="block min-h-control w-full px-3 py-1 text-start text-sm font-normal transition-colors duration-150 hover:bg-logo-primary/10 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent-text"
              onClick={() => pick(format)}
            >
              <span className="whitespace-nowrap">
                {t(`meetings.transcript.exportFormats.${format}`)}
              </span>
            </button>
          ))}
        </div>
      </FloatingPanel>
    </>
  );
};
