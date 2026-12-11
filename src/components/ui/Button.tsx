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
   * beside it, for the way out of a dialog (Cancel, Not now) and for moving
   * back (All meetings). `destructive` is the red confirm of an action that
   * deletes something for good; undoable deletes (Trash, a model that
   * downloads again) and the buttons that open a deletion stay `default`,
   * even in a row. `ghost` has no fill. Unset, it is `default`, or
   * `secondary` inside a settings row. */
  variant?: "default" | "secondary" | "ghost" | "destructive";
  /** Shown on hover and focus, as an Astryx tooltip. */
  title?: string;
  ref?: React.Ref<HTMLButtonElement>;
}

/**
 * Astryx lays out an icon, the label and an end slot itself; content handed
 * to it as `children` is stacked in one box instead. So `<Icon /> text` and
 * `text <Caret />`, the shapes Murmur's buttons use, become `icon`, `label`
 * and `endContent`. Anything else is passed through as `children`.
 */
function splitContent(children: React.ReactNode): {
  icon?: React.ReactNode;
  text?: string;
  end?: React.ReactNode;
  rest?: React.ReactNode;
} {
  if (typeof children === "string") return { text: children };
  const parts = React.Children.toArray(children);
  const texts = parts.filter(
    (part) => typeof part === "string" || typeof part === "number",
  );
  if (texts.length !== 1 || parts.length > 3) return { rest: children };
  const at = parts.indexOf(texts[0]);
  const before = parts.slice(0, at);
  const after = parts.slice(at + 1);
  if (before.length > 1 || after.length > 1) return { rest: children };
  return {
    icon: before[0],
    text: String(texts[0]).trim(),
    end: after[0],
  };
}

/** The text of `node`, for a button whose content is not a plain label:
 * Astryx names such a button with `label`, and an empty one would hide the
 * visible words from screen readers. */
function textOf(node: React.ReactNode): string {
  if (typeof node === "string" || typeof node === "number") return `${node}`;
  if (Array.isArray(node)) return node.map(textOf).join("");
  if (React.isValidElement<{ children?: React.ReactNode }>(node)) {
    return textOf(node.props.children);
  }
  return "";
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
  const { icon, text, end, rest } = splitContent(children);
  const label =
    text ??
    props["aria-label"] ??
    (textOf(rest).replace(/\s+/g, " ").trim() || title || "");
  return (
    <AstryxButton
      {...props}
      type={type}
      label={label}
      icon={icon}
      endContent={end}
      // Astryx renders `children` in place of the label text when given.
      children={rest}
      variant={resolved === "default" ? "primary" : resolved}
      size={size === "text" ? "lg" : "md"}
      isDisabled={disabled}
      tooltip={title}
      data-control={size}
      className={`${size === "text" ? "min-w-control-button" : ""} ${resolved === "destructive" ? "murmur-destructive" : ""} ${className}`}
    />
  );
};
