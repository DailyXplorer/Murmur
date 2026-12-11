import React, { useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CaretDownIcon } from "@phosphor-icons/react/dist/csr/CaretDown";
import { CheckIcon } from "@phosphor-icons/react/dist/csr/Check";
import { FloatingPanel } from "./FloatingPanel";
import {
  FIELD_INTERACTIVE_CLASSES,
  FIELD_SIZE_CLASSES,
  FIELD_SURFACE_CLASSES,
} from "./controlClasses";

export interface DropdownOption {
  value: string;
  label: string;
  disabled?: boolean;
}

interface DropdownProps {
  options: DropdownOption[];
  className?: string;
  selectedValue: string | null;
  onSelect: (value: string) => void;
  placeholder?: string;
  disabled?: boolean;
  onRefresh?: () => void;
}

/** Listbox trigger that opens a portaled option list with a single tab stop. */
export const Dropdown: React.FC<DropdownProps> = ({
  options,
  selectedValue,
  onSelect,
  className = "",
  placeholder = "Select an option...",
  disabled = false,
  onRefresh,
}) => {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const dropdownRef = useRef<HTMLButtonElement>(null);
  const triggerId = useId();
  const menuId = useId();
  const isDropdownOpen = isOpen && !disabled;

  useEffect(() => {
    if (disabled) setIsOpen(false);
  }, [disabled]);

  const selectedOption = options.find(
    (option) => option.value === selectedValue,
  );
  const initialTabStopValue =
    options.find((option) => option.value === selectedValue && !option.disabled)
      ?.value ?? options.find((option) => !option.disabled)?.value;

  const handleSelect = (value: string) => {
    onSelect(value);
    setIsOpen(false);
  };

  const handleToggle = () => {
    if (disabled) return;
    if (!isOpen && onRefresh) onRefresh();
    setIsOpen(!isOpen);
  };

  const handleDismiss = useCallback(() => setIsOpen(false), []);

  return (
    <div className={`relative ${className}`}>
      <button
        ref={dropdownRef}
        id={triggerId}
        type="button"
        data-control="field"
        className={`${FIELD_SIZE_CLASSES} ${FIELD_SURFACE_CLASSES} grid w-full min-w-[200px] grid-cols-[1fr_auto] items-center gap-2 transition-[background-color,border-color,transform] duration-150 active:scale-[0.98] ${
          disabled
            ? "cursor-not-allowed opacity-50"
            : `cursor-pointer ${FIELD_INTERACTIVE_CLASSES}`
        }`}
        onClick={handleToggle}
        disabled={disabled}
        aria-haspopup="listbox"
        aria-expanded={isDropdownOpen}
        aria-controls={isDropdownOpen ? menuId : undefined}
      >
        <span className="truncate">{selectedOption?.label || placeholder}</span>
        <CaretDownIcon
          size={14}
          className={`transition-transform duration-200 ${isDropdownOpen ? "transform rotate-180" : ""}`}
          aria-hidden="true"
        />
      </button>
      <FloatingPanel
        open={isDropdownOpen}
        anchorRef={dropdownRef}
        onDismiss={handleDismiss}
        focusFirstOptionOnOpen={true}
        className="overflow-y-auto rounded-[var(--radius-element)] border border-[var(--color-border)] bg-[var(--color-background-popover)] p-1 shadow-[var(--shadow-high)]"
      >
        <div id={menuId} role="listbox" aria-labelledby={triggerId}>
          {options.length === 0 ? (
            <div className="px-2 py-1 text-sm text-[var(--color-text-secondary)]">
              {t("common.noOptionsFound")}
            </div>
          ) : (
            options.map((option) => (
              <button
                key={option.value}
                type="button"
                role="option"
                aria-selected={selectedValue === option.value}
                tabIndex={option.value === initialTabStopValue ? 0 : -1}
                className="ax-menu-item"
                onClick={() => handleSelect(option.value)}
                disabled={option.disabled}
              >
                <span className="min-w-0 flex-1 whitespace-normal break-words">
                  {option.label}
                </span>
                {/* Astryx menus mark the chosen option with a check. */}
                {selectedValue === option.value && (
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
