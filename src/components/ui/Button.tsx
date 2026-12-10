import React, { useContext } from "react";
import { Button as AstryxButton } from "@astryxdesign/core/Button";
import { InSettingsRow } from "./rowContext";

type NativeProps = Omit<
  React.ButtonHTMLAttributes<HTMLButtonElement>,
  "children" | "title" | "color"
>;

interface ButtonProps extends NativeProps {
  /** The label. Plain text is the button's accessible name; other content
   * needs an `aria-label`. */
  children: React.ReactNode;
  /** `text` buttons all share one width, so buttons side by side match; a
   * label that does not fit (in a long locale) widens its button. `chip` fits
   * its content. Icon-only actions use `IconButton`. */
  size?: "text" | "chip";
  /** `default` is the filled accent button. `secondary` is the quiet one
   * beside it, for the way out of a dialog (Cancel, Not now). `destructive`
   * is the red confirm of an action that deletes something for good;
   * undoable deletes (Trash, a model that downloads again) and the rows that
   * open such a dialog stay `default`. Unset, it is `default`, or
   * `secondary` inside a settings row. */
  variant?: "default" | "secondary" | "destructive";
  /** Shown on hover and focus, as an Astryx tooltip. */
  title?: string;
  ref?: React.Ref<HTMLButtonElement>;
}

/** The filled, accent-coloured button (Astryx `primary`); `variant="destructive"`
 * makes it red. */
export const Button: React.FC<ButtonProps> = ({
  children,
  className = "",
  size = "text",
  variant,
  disabled,
  title,
  type = "button",
  ...props
}) => {
  // Unset, a button is filled, except in a settings row (rowContext.ts).
  const inRow = useContext(InSettingsRow);
  const resolved = variant ?? (inRow ? "secondary" : "default");
  const label =
    typeof children === "string"
      ? children
      : (props["aria-label"] ?? title ?? "");
  return (
    <AstryxButton
      {...props}
      type={type}
      label={label}
      // Astryx renders `children` in place of the label text when given.
      children={typeof children === "string" ? undefined : children}
      variant={resolved === "default" ? "primary" : resolved}
      size={size === "text" ? "lg" : "md"}
      isDisabled={disabled}
      tooltip={title}
      data-control={size}
      className={`${size === "text" ? "min-w-control-button" : ""} ${className}`}
    />
  );
};
