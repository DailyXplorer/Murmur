import React, { useEffect, useId, useRef } from "react";
import { createPortal } from "react-dom";
import { XIcon } from "@phosphor-icons/react/dist/csr/X";
import { LAYER_Z_INDEX } from "@/lib/constants/layers";
import {
  DIALOG_FLOATING_LAYERS,
  FloatingLayerContext,
} from "./FloatingLayerContext";
import { useDismissableLayer } from "./DismissableLayer";
import { IconButton } from "./IconButton";
import { InSettingsRow } from "./rowContext";
import { DescriptionTooltip } from "./SettingContainer";

const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  "textarea:not([disabled])",
  "input:not([disabled])",
  "select:not([disabled])",
  "[tabindex]:not([tabindex='-1'])",
].join(",");

interface DialogProps {
  open: boolean;
  title: React.ReactNode;
  /** Shown in an info bubble after the title, as on a settings row. */
  titleInfo?: string;
  children: React.ReactNode;
  onOpenChange: (open: boolean) => void;
  description?: React.ReactNode;
  footer?: React.ReactNode;
  closeLabel: string;
  dismissible?: boolean;
  closeOnBackdrop?: boolean;
  showCloseButton?: boolean;
  initialFocusRef?: React.RefObject<HTMLElement | null>;
  className?: string;
  contentClassName?: string;
  contentFades?: boolean;
  /** Room for a grid of controls; the default width is that of a text. */
  wide?: boolean;
}

/** True when the element is not hidden by CSS visibility or display. */
const isVisible = (element: HTMLElement) => {
  const style = window.getComputedStyle(element);
  return style.visibility !== "hidden" && style.display !== "none";
};

/** Returns enabled, visible focusable descendants of a dialog container. */
const getFocusableElements = (container: HTMLElement) =>
  Array.from(
    container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR),
  ).filter(
    (element) =>
      !element.hasAttribute("disabled") &&
      element.getAttribute("aria-hidden") !== "true" &&
      isVisible(element),
  );

/** Modal dialog that traps Tab and coordinates Escape with stacked layers. */
export const Dialog: React.FC<DialogProps> = ({
  open,
  title,
  titleInfo,
  children,
  onOpenChange,
  description,
  footer,
  closeLabel,
  dismissible = true,
  closeOnBackdrop = true,
  showCloseButton = true,
  initialFocusRef,
  className = "",
  contentClassName = "",
  contentFades = true,
  wide = false,
}) => {
  const titleId = useId();
  const descriptionId = useId();
  const contentRef = useRef<HTMLDivElement>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const handleEscape = React.useCallback(
    (event: KeyboardEvent) => {
      if (!dismissible) return;
      event.preventDefault();
      onOpenChange(false);
    },
    [dismissible, onOpenChange],
  );
  const isTopmostLayer = useDismissableLayer(
    open,
    LAYER_Z_INDEX.dialog,
    dismissible ? handleEscape : undefined,
  );

  useEffect(() => {
    if (!open) return;

    previousFocusRef.current =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;

    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";

    const focusDialog = () => {
      const fallback = contentRef.current;
      const target = initialFocusRef?.current ?? fallback;
      target?.focus();
    };

    const animationFrame = requestAnimationFrame(focusDialog);

    return () => {
      cancelAnimationFrame(animationFrame);
      document.body.style.overflow = previousOverflow;
      previousFocusRef.current?.focus();
      previousFocusRef.current = null;
    };
  }, [initialFocusRef, open]);

  useEffect(() => {
    if (!open) return;

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Tab" || !contentRef.current || !isTopmostLayer()) {
        return;
      }

      const focusableElements = getFocusableElements(contentRef.current);
      if (focusableElements.length === 0) {
        event.preventDefault();
        contentRef.current.focus();
        return;
      }

      const firstElement = focusableElements[0];
      const lastElement = focusableElements[focusableElements.length - 1];
      const activeElement = document.activeElement;

      if (activeElement === contentRef.current) {
        event.preventDefault();
        if (event.shiftKey) {
          lastElement.focus();
        } else {
          firstElement.focus();
        }
      } else if (event.shiftKey && activeElement === firstElement) {
        event.preventDefault();
        lastElement.focus();
      } else if (!event.shiftKey && activeElement === lastElement) {
        event.preventDefault();
        firstElement.focus();
      }
    };

    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [isTopmostLayer, open]);

  if (!open) return null;

  // The rest of a double click on the button that opened the dialog lands on
  // the backdrop when that button lies outside the panel.
  const handleBackdropMouseDown = (event: React.MouseEvent<HTMLDivElement>) => {
    if (
      event.detail <= 1 &&
      dismissible &&
      closeOnBackdrop &&
      isTopmostLayer() &&
      event.target === event.currentTarget
    ) {
      onOpenChange(false);
    }
  };
  const contentStyle: React.CSSProperties | undefined = contentFades
    ? {
        maskImage:
          "linear-gradient(to bottom, transparent 0, black 10px, black calc(100% - 20px), transparent 100%)",
        WebkitMaskImage:
          "linear-gradient(to bottom, transparent 0, black 10px, black calc(100% - 20px), transparent 100%)",
      }
    : undefined;

  return createPortal(
    <FloatingLayerContext.Provider value={DIALOG_FLOATING_LAYERS}>
      {/* A dialog opened from a settings row is not part of the row: its
          confirm is the filled button again. */}
      <InSettingsRow.Provider value={false}>
        <div
          className="fixed inset-0 flex items-center justify-center bg-[var(--color-overlay)] p-4 sm:p-6"
          style={{ zIndex: LAYER_Z_INDEX.dialog }}
          onMouseDown={handleBackdropMouseDown}
        >
          <div
            ref={contentRef}
            role="dialog"
            aria-modal="true"
            aria-labelledby={titleId}
            aria-describedby={description ? descriptionId : undefined}
            tabIndex={-1}
            // Astryx's dialog surface: popover background, container radius,
            // the high shadow, no frame.
            className={`flex max-h-[calc(100dvh-2rem)] w-full ${wide ? "max-w-2xl" : "max-w-lg"} flex-col overflow-hidden rounded-[var(--radius-container)] bg-[var(--color-background-popover)] shadow-[var(--shadow-high)] outline-none sm:max-h-[calc(100dvh-3rem)] ${className}`}
          >
            <div className="flex shrink-0 items-start justify-between gap-3 px-5 pt-4 pb-2">
              <div className="min-w-0">
                <div className="flex min-w-0 items-center gap-0.5">
                  <h2
                    id={titleId}
                    className="font-title text-[length:var(--text-heading-3-size)] leading-[var(--text-heading-3-leading)] font-semibold text-[var(--color-text-primary)]"
                  >
                    {title}
                  </h2>
                  {/* The (i) is taller than a line of the title and would push
                    the description down. */}
                  {titleInfo && (
                    <span className="flex h-6 items-center ps-1">
                      <DescriptionTooltip
                        description={titleInfo}
                        position="top"
                      />
                    </span>
                  )}
                </div>
                {description && (
                  <p
                    id={descriptionId}
                    className="mt-1 text-sm text-[var(--color-text-secondary)]"
                  >
                    {description}
                  </p>
                )}
              </div>
              {dismissible && showCloseButton && (
                <IconButton
                  size="compact"
                  label={closeLabel}
                  onClick={() => onOpenChange(false)}
                >
                  <XIcon size={15} aria-hidden="true" />
                </IconButton>
              )}
            </div>
            <div
              className={`min-h-0 overflow-y-auto px-5 pb-4 pt-2 ${contentClassName}`}
              style={contentStyle}
            >
              {children}
            </div>
            {footer && (
              <div className="flex shrink-0 justify-end gap-2 px-5 pt-2 pb-4">
                {footer}
              </div>
            )}
          </div>
        </div>
      </InSettingsRow.Provider>
    </FloatingLayerContext.Provider>,
    document.body,
  );
};
