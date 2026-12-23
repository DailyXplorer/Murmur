import React, {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { CaretDownIcon } from "@phosphor-icons/react/dist/csr/CaretDown";
import { useTranslation } from "react-i18next";
import { CheckIcon } from "@phosphor-icons/react/dist/csr/Check";
import { fold } from "@/lib/meetings/search";
import { FloatingPanel } from "../ui/FloatingPanel";
import { Input } from "../ui/Input";
import {
  FIELD_INTERACTIVE_CLASSES,
  FIELD_SIZE_CLASSES,
  FIELD_SURFACE_CLASSES,
} from "../ui/controlClasses";

export interface LanguageMenuOption {
  value: string;
  /** Shown in the list. */
  name: string;
  /** Matched by the search too: the English name of a language. */
  label: string;
}

interface LanguageMenuProps {
  options: LanguageMenuOption[];
  selected: string;
  /** Shown on the trigger. */
  selectedName: string;
  onSelect: (value: string) => unknown;
  disabled?: boolean;
}

/** A field-sized trigger that opens a searchable, portaled list of
 * recognition languages. */
export const LanguageMenu: React.FC<LanguageMenuProps> = ({
  options,
  selected,
  selectedName,
  onSelect,
  disabled = false,
}) => {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const triggerRef = useRef<HTMLButtonElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const triggerId = useId();
  const menuId = useId();
  const isMenuOpen = isOpen && !disabled;

  useEffect(() => {
    if (isMenuOpen && searchInputRef.current) {
      searchInputRef.current.focus();
    }
  }, [isMenuOpen]);

  const filtered = useMemo(() => {
    const query = fold(searchQuery.trim());
    const matches = options.filter(
      (option) =>
        fold(option.name).includes(query) || fold(option.label).includes(query),
    );
    // Enter takes the first match, so a language whose name starts with what
    // was typed goes before one that has it further in ("danes" in Spanish:
    // Danés, then Sundanés), and first of all one with the same accents
    // ("gale" in Portuguese: Galego, then Galês).
    const typed = searchQuery.trim().toLowerCase();
    const rank = ({ name, label }: LanguageMenuOption) => {
      if ([name, label].some((text) => text.toLowerCase().startsWith(typed)))
        return 0;
      return [name, label].some((text) => fold(text).startsWith(query)) ? 1 : 2;
    };
    return matches.sort((a, b) => rank(a) - rank(b));
  }, [searchQuery, options]);
  const initialTabStopValue =
    filtered.find((option) => option.value === selected)?.value ??
    filtered[0]?.value;

  const handleSelect = async (value: string) => {
    await onSelect(value);
    setIsOpen(false);
    setSearchQuery("");
    // The save can take a while: the trigger gets the focus back only if
    // nothing else took it meanwhile.
    requestAnimationFrame(() => {
      const active = document.activeElement;
      if (!active || active === document.body) triggerRef.current?.focus();
    });
  };

  const handleToggle = () => {
    if (disabled) return;
    setIsOpen(!isOpen);
  };

  const handleDismiss = useCallback(() => {
    setIsOpen(false);
    setSearchQuery("");
  }, []);

  const handleKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter" && filtered.length > 0) {
      void handleSelect(filtered[0].value);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      listRef.current
        ?.querySelector<HTMLElement>('[role="option"]:not([disabled])')
        ?.focus();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      handleDismiss();
      triggerRef.current?.focus();
    }
  };

  return (
    <div className="relative min-w-0 flex-1">
      <button
        ref={triggerRef}
        id={triggerId}
        type="button"
        data-control="field"
        className={`${FIELD_SIZE_CLASSES} ${FIELD_SURFACE_CLASSES} flex w-full min-w-[200px] items-center justify-between transition-[background-color,border-color] duration-150 ${
          disabled
            ? "opacity-50 cursor-not-allowed"
            : `cursor-pointer ${FIELD_INTERACTIVE_CLASSES}`
        }`}
        onClick={handleToggle}
        disabled={disabled}
        aria-haspopup="listbox"
        aria-expanded={isMenuOpen}
        aria-controls={isMenuOpen ? menuId : undefined}
      >
        <span className="truncate">{selectedName}</span>
        <CaretDownIcon
          size={14}
          className={`ms-2 transition-transform duration-200 ${
            isMenuOpen ? "transform rotate-180" : ""
          }`}
        />
      </button>

      <FloatingPanel
        open={isMenuOpen}
        anchorRef={triggerRef}
        onDismiss={handleDismiss}
        className="flex flex-col overflow-hidden ax-popover"
      >
        <div className="border-b border-[var(--color-border)] p-1.5">
          <Input
            ref={searchInputRef}
            type="text"
            value={searchQuery}
            onChange={(event) => setSearchQuery(event.target.value)}
            onKeyDown={handleKeyDown}
            placeholder={t("settings.general.language.searchPlaceholder")}
            className="w-full"
          />
        </div>

        <div
          ref={listRef}
          id={menuId}
          role="listbox"
          aria-labelledby={triggerId}
          className="min-h-0 flex-1 overflow-y-auto p-1"
        >
          {filtered.length === 0 ? (
            <div className="px-2 py-2 text-center text-sm text-[var(--color-text-secondary)]">
              {t("settings.general.language.noResults")}
            </div>
          ) : (
            filtered.map((option) => (
              <button
                key={option.value}
                type="button"
                role="option"
                aria-selected={selected === option.value}
                tabIndex={option.value === initialTabStopValue ? 0 : -1}
                className="ax-menu-item"
                onClick={() => void handleSelect(option.value)}
              >
                <span className="min-w-0 flex-1 truncate">{option.name}</span>
                {selected === option.value && (
                  <CheckIcon
                    size={14}
                    className="shrink-0 text-[var(--color-icon-accent)]"
                    aria-hidden="true"
                  />
                )}
              </button>
            ))
          )}
        </div>
      </FloatingPanel>
    </div>
  );
};
