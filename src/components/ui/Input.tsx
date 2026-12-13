import React from "react";
import {
  FIELD_INTERACTIVE_CLASSES,
  FIELD_SIZE_CLASSES,
  FIELD_SURFACE_CLASSES,
} from "./controlClasses";

export const Input = React.forwardRef<
  HTMLInputElement,
  React.InputHTMLAttributes<HTMLInputElement>
>(({ className = "", disabled, ...props }, ref) => {
  const interactiveClasses = disabled
    ? "cursor-not-allowed border-[var(--color-border)] bg-[var(--color-background-muted)] text-[var(--color-text-disabled)]"
    : `${FIELD_SURFACE_CLASSES} ${FIELD_INTERACTIVE_CLASSES} focus:outline-2 focus:outline-offset-2 focus:outline-[var(--focus-outline-color)]`;

  return (
    <input
      ref={ref}
      data-control="field"
      className={`${FIELD_SIZE_CLASSES} transition-[border-color,outline-color] duration-150 placeholder:text-[var(--color-text-secondary)] ${interactiveClasses} ${className}`}
      disabled={disabled}
      {...props}
    />
  );
});
Input.displayName = "Input";
