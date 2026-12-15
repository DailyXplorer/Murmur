import { DescriptionTooltip } from "./SettingContainer";

interface RadioOptionProps<T extends string> {
  name: string;
  value: T;
  checked: boolean;
  disabled: boolean;
  title: string;
  /** The option's explanation, in its info bubble. */
  description?: string;
  onSelect: (value: T) => void;
  /** The padding, which sets the option's click target. */
  className?: string;
}

/** One choice of a `role="radiogroup"`: a title, with an info bubble for its
 * description when there is one. */
export const RadioOption = <T extends string>({
  name,
  value,
  checked,
  disabled,
  title,
  description,
  onSelect,
  className = "px-4 py-2.5",
}: RadioOptionProps<T>) => (
  <label
    className={`flex items-center gap-3 ${className} ${disabled ? "cursor-not-allowed" : "cursor-pointer"}`}
  >
    <input
      type="radio"
      name={name}
      value={value}
      checked={checked}
      disabled={disabled}
      onChange={() => onSelect(value)}
      // Astryx's radio: a control-coloured ring that fills with the accent.
      className="size-4 shrink-0 cursor-[inherit] appearance-none rounded-full border border-[var(--color-border-control)] bg-[var(--color-background-surface)] transition-shadow duration-200 checked:border-transparent checked:bg-[var(--color-on-accent)] checked:shadow-[inset_0_0_0_4.5px_var(--color-accent)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--focus-outline-color)] disabled:opacity-50"
    />
    <span className="flex min-w-0 items-center gap-0.5">
      <span
        className={`min-w-0 text-sm font-medium text-[var(--color-text-primary)] ${disabled ? "opacity-50" : ""}`}
      >
        {title}
      </span>
      {description && (
        <DescriptionTooltip description={description} position="right" />
      )}
    </span>
  </label>
);
