import React, { useCallback, useEffect, useId, useRef, useState } from "react";
import { InfoIcon } from "@phosphor-icons/react/dist/csr/Info";
import {
  DIALOG_FLOATING_LAYERS,
  useFloatingLayers,
} from "./FloatingLayerContext";
import { Tooltip, type TooltipPosition } from "./Tooltip";
import { InSettingsRow } from "./rowContext";

interface SettingContainerProps {
  title: string;
  /** The row's explanation, shown in its info bubble and nowhere else. */
  description: string;
  children: React.ReactNode;
  /** Shown under the title, in the text column. A control or a live status,
   * never an explanation: that goes in `description`. */
  detail?: React.ReactNode;
  grouped?: boolean;
  layout?: "horizontal" | "stacked";
  disabled?: boolean;
  tooltipPosition?: "top" | "bottom";
  /** `rail`: the control takes the shared rail, so fields and dropdowns of a
   * group line up. `fit`: the control takes only its own width (a switch),
   * leaving the rest of the row to the title. */
  controlWidth?: "rail" | "fit";
}

interface DescriptionTooltipProps {
  description: string;
  position: TooltipPosition;
}

const TOOLTIP_HIDE_DELAY_MS = 150;

export const DescriptionTooltip: React.FC<DescriptionTooltipProps> = ({
  description,
  position,
}) => {
  const [visible, setVisible] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const hideTimeoutRef = useRef<number | null>(null);
  const tooltipId = useId();
  const inDialog = useFloatingLayers() === DIALOG_FLOATING_LAYERS;

  const clearHideTimeout = useCallback(() => {
    if (hideTimeoutRef.current === null) return;

    window.clearTimeout(hideTimeoutRef.current);
    hideTimeoutRef.current = null;
  }, []);

  const showTooltip = useCallback(() => {
    clearHideTimeout();
    setVisible(true);
  }, [clearHideTimeout]);

  const hideTooltip = useCallback(() => {
    clearHideTimeout();
    setVisible(false);
  }, [clearHideTimeout]);

  const scheduleTooltipHide = useCallback(() => {
    clearHideTimeout();
    hideTimeoutRef.current = window.setTimeout(() => {
      hideTimeoutRef.current = null;
      setVisible(false);
    }, TOOLTIP_HIDE_DELAY_MS);
  }, [clearHideTimeout]);

  useEffect(() => clearHideTimeout, [clearHideTimeout]);

  useEffect(() => {
    if (!visible) return;

    const handleClickOutside = (event: MouseEvent) => {
      if (
        triggerRef.current &&
        event.target instanceof Node &&
        !triggerRef.current.contains(event.target)
      ) {
        hideTooltip();
      }
    };
    // In a dialog the same Escape would close the dialog too. The bubble takes
    // it first, in the capture phase, and marks it handled for the dismissable
    // layers. It does not register as one, because the dialog must stay the
    // topmost layer to keep Tab inside.
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (inDialog) event.preventDefault();
      hideTooltip();
    };
    const keyOptions = { capture: inDialog };

    document.addEventListener("mousedown", handleClickOutside);
    document.addEventListener("keydown", handleKeyDown, keyOptions);
    return () => {
      document.removeEventListener("mousedown", handleClickOutside);
      document.removeEventListener("keydown", handleKeyDown, keyOptions);
    };
  }, [hideTooltip, inDialog, visible]);

  return (
    // The hit area is a control tall but only 2rem wide: it reaches 10px past
    // the icon, inside the row's 1rem gap, so it never covers the control.
    <span className="-my-1 inline-flex h-control w-5 shrink-0 items-center">
      <button
        ref={triggerRef}
        type="button"
        aria-label={description}
        aria-describedby={visible ? tooltipId : undefined}
        className="relative inline-flex size-5 shrink-0 items-center justify-center rounded-[var(--radius-inner)] text-[var(--color-icon-secondary)] transition-colors duration-150 after:absolute after:start-0 after:top-1/2 after:h-control after:w-8 after:-translate-y-1/2 hover:text-[var(--color-icon-accent)] focus-visible:outline-2 focus-visible:outline-[var(--focus-outline-color)]"
        onMouseEnter={showTooltip}
        onMouseLeave={scheduleTooltipHide}
        onFocus={showTooltip}
        onBlur={hideTooltip}
        onClick={showTooltip}
      >
        <InfoIcon size={16} aria-hidden="true" />
      </button>
      {visible && (
        <Tooltip
          id={tooltipId}
          targetRef={triggerRef}
          position={position}
          onMouseEnter={showTooltip}
          onMouseLeave={scheduleTooltipHide}
        >
          <p className="text-center text-[length:var(--text-supporting-size)] leading-[var(--text-supporting-leading)]">
            {description}
          </p>
        </Tooltip>
      )}
    </span>
  );
};

export const SettingContainer: React.FC<SettingContainerProps> = ({
  title,
  description,
  children,
  detail,
  grouped = false,
  layout = "horizontal",
  disabled = false,
  tooltipPosition = "top",
  controlWidth = "rail",
}) => {
  const titleClasses = `min-w-0 truncate whitespace-nowrap text-sm font-medium text-[var(--color-text-primary)] ${disabled ? "opacity-50" : ""}`;
  const containerClasses = grouped
    ? "py-3"
    : "rounded-[var(--radius-container)] border border-[var(--color-border)] bg-[var(--color-background-card)] px-4 py-3";

  if (layout === "stacked") {
    return (
      <div data-setting-row className={containerClasses}>
        <div className="mb-2 flex min-w-0 items-center gap-0.5">
          <h3 className={titleClasses} title={title}>
            {title}
          </h3>
          <DescriptionTooltip
            description={description}
            position={tooltipPosition}
          />
        </div>
        {detail}
        <div className="w-full">
          <InSettingsRow.Provider value={true}>
            {children}
          </InSettingsRow.Provider>
        </div>
      </div>
    );
  }

  const horizontalContainerClasses = grouped
    ? "flex min-h-[48px] items-center justify-between gap-4 py-1.5"
    : "flex min-h-14 items-center justify-between gap-4 rounded-[var(--radius-container)] border border-[var(--color-border)] bg-[var(--color-background-card)] px-4 py-2";

  return (
    <div data-setting-row className={horizontalContainerClasses}>
      <div className="min-w-0 flex-1">
        <div className="flex min-w-0 items-center gap-0.5">
          <h3 className={titleClasses} title={title}>
            {title}
          </h3>
          <DescriptionTooltip
            description={description}
            position={tooltipPosition}
          />
        </div>
        {detail}
      </div>
      <div
        className={`relative shrink-0 text-end ${controlWidth === "rail" ? "w-[var(--settings-control-rail-width)]" : ""}`}
      >
        <InSettingsRow.Provider value={true}>{children}</InSettingsRow.Provider>
      </div>
    </div>
  );
};
