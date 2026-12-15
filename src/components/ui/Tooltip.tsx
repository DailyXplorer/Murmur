import React, { useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useFloatingLayers } from "./FloatingLayerContext";

export type TooltipPosition = "top" | "bottom" | "right";

interface TooltipCoords {
  top: number;
  left: number;
}

interface TooltipProps {
  id?: string;
  targetRef: React.RefObject<HTMLElement | null>;
  position?: TooltipPosition;
  children: React.ReactNode;
  onMouseEnter?: React.MouseEventHandler<HTMLDivElement>;
  onMouseLeave?: React.MouseEventHandler<HTMLDivElement>;
}

const TOOLTIP_WIDTH = 200;
const VIEWPORT_PADDING = 12;
const GAP = 8;

export const Tooltip: React.FC<TooltipProps> = ({
  id,
  targetRef,
  position = "top",
  children,
  onMouseEnter,
  onMouseLeave,
}) => {
  const { tooltip: tooltipZIndex } = useFloatingLayers();
  const [coords, setCoords] = useState<TooltipCoords | null>(null);
  const tooltipRef = useRef<HTMLDivElement>(null);

  // A fixed bubble swallows wheel gestures in WebKit. Portal into the
  // page's scroll area so the browser scrolls the bubble with its trigger.
  // Dialogs outside the page still need a portal above their own layers.
  const scroller = targetRef.current?.closest<HTMLElement>(
    "[data-settings-scroll]",
  );

  useLayoutEffect(() => {
    const updatePosition = () => {
      if (!targetRef.current || !tooltipRef.current) return;
      const target = targetRef.current.getBoundingClientRect();
      const bounds = scroller?.getBoundingClientRect();
      const width = scroller?.clientWidth ?? window.innerWidth;
      const height = scroller?.clientHeight ?? window.innerHeight;
      const bubbleHeight = tooltipRef.current.offsetHeight;
      const scrollTop = scroller?.scrollTop ?? 0;
      const targetTop = target.top - (bounds?.top ?? 0);
      if (position === "right") {
        // A translated choice below this one can be wider. Clear its
        // info button too, and keep the heading above the group readable.
        const group = targetRef.current.closest('[role="radiogroup"]');
        let edge = target.right;
        group?.querySelectorAll("button").forEach((button) => {
          edge = Math.max(edge, button.getBoundingClientRect().right);
        });
        const right = edge - (bounds?.left ?? 0) + GAP;
        if (right + TOOLTIP_WIDTH + VIEWPORT_PADDING <= width) {
          const top = Math.max(
            VIEWPORT_PADDING,
            Math.min(targetTop - GAP, height - bubbleHeight - VIEWPORT_PADDING),
          );
          setCoords({ left: right, top: top + scrollTop });
          return;
        }
      }
      const center = target.left + target.width / 2 - (bounds?.left ?? 0);
      const left = Math.max(
        VIEWPORT_PADDING,
        Math.min(
          center - TOOLTIP_WIDTH / 2,
          width - TOOLTIP_WIDTH - VIEWPORT_PADDING,
        ),
      );
      const above = targetTop - GAP - bubbleHeight;
      const below = target.bottom - (bounds?.top ?? 0) + GAP;
      const useTop =
        position !== "bottom"
          ? above >= VIEWPORT_PADDING
          : below + bubbleHeight > height - VIEWPORT_PADDING;
      setCoords({
        left,
        top: (useTop ? above : below) + scrollTop,
      });
    };
    updatePosition();
    if (!scroller) window.addEventListener("scroll", updatePosition, true);
    window.addEventListener("resize", updatePosition);

    return () => {
      window.removeEventListener("scroll", updatePosition, true);
      window.removeEventListener("resize", updatePosition);
    };
  }, [scroller, position, targetRef, children]);

  // Drawn like Astryx's popovers (surface, hairline border, soft shadow);
  // Murmur keeps its own positioning, which the info bubbles' tests rely on.
  return createPortal(
    <div
      id={id}
      ref={tooltipRef}
      role="tooltip"
      style={{
        position: scroller ? "absolute" : "fixed",
        top: coords?.top ?? -9999,
        left: coords?.left ?? -9999,
        width: TOOLTIP_WIDTH,
        zIndex: tooltipZIndex,
        opacity: coords ? 1 : 0,
        background: "var(--color-background-popover)",
        border: "1px solid var(--color-border)",
        borderRadius: "var(--radius-element)",
        boxShadow: "var(--shadow-med)",
        color: "var(--color-text-primary)",
      }}
      className="whitespace-normal px-3 py-2 transition-opacity duration-150"
      onMouseEnter={onMouseEnter}
      onMouseLeave={onMouseLeave}
    >
      {children}
    </div>,
    scroller ?? document.body,
  );
};
