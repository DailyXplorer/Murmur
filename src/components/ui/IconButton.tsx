import React, { createContext, useContext } from "react";
import { IconButton as AstryxIconButton } from "@astryxdesign/core/IconButton";

type IconButtonSize = "control" | "compact";

const ToolbarSize = createContext<IconButtonSize>("control");

interface IconButtonProps extends Omit<
  React.ButtonHTMLAttributes<HTMLButtonElement>,
  "aria-label" | "title" | "color"
> {
  /** Read by screen readers and shown as the tooltip. */
  label: string;
  /** `compact` sits in toolbars; `control` lines up with fields and buttons.
   * Inside an `IconToolbar` it is `compact` unless set. */
  size?: IconButtonSize;
  /** A toggle that is on, or the button of a menu that is open: drawn with
   * the accent tint. The caller sets the matching aria state. */
  active?: boolean;
  ref?: React.Ref<HTMLButtonElement>;
}

/** An unframed (ghost) Astryx icon button; its label is its tooltip. */
export const IconButton: React.FC<IconButtonProps> = ({
  label,
  size,
  active = false,
  className = "",
  children,
  disabled,
  type = "button",
  ...props
}) => {
  const toolbarSize = useContext(ToolbarSize);
  const resolvedSize = size ?? toolbarSize;
  return (
    <AstryxIconButton
      {...props}
      type={type}
      label={label}
      tooltip={label}
      icon={children}
      variant="ghost"
      size={resolvedSize === "control" ? "lg" : "sm"}
      isDisabled={disabled}
      data-control={resolvedSize === "control" ? "icon" : undefined}
      data-active={active ? "true" : undefined}
      className={`${resolvedSize === "compact" ? "murmur-icon-toolbar" : ""} ${active ? "murmur-icon-active" : ""} ${className}`}
    />
  );
};

/**
 * A tight row of icon actions, such as copy, star and delete. Every group of
 * icon actions uses it, so they share one size, gap and hover.
 */
export const IconToolbar: React.FC<{ children: React.ReactNode }> = ({
  children,
}) => (
  <ToolbarSize.Provider value="compact">
    <div className="flex shrink-0 items-center gap-0.5">{children}</div>
  </ToolbarSize.Provider>
);
