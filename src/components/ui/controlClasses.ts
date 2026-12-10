/** Size and shape of every single-line field: text and number inputs,
 * dropdown triggers, shortcut fields and path fields. Drawn like Astryx's
 * text input (36 px, element radius) so they sit beside Astryx controls. */
export const FIELD_SIZE_CLASSES =
  "h-control rounded-[var(--radius-element)] border px-3 text-start text-sm font-normal";

/** Resting colors of a field; hover, focus and recording states replace them. */
export const FIELD_SURFACE_CLASSES =
  "border-[var(--color-border-emphasized)] bg-[var(--color-background-surface)] text-[var(--color-text-primary)]";

/** Hover and focus of an enabled field. */
export const FIELD_INTERACTIVE_CLASSES =
  "hover:border-[var(--color-border-control)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--focus-outline-color)]";
