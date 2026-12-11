import React from "react";
import { useTranslation } from "react-i18next";
import { Slider as AstryxSlider } from "@astryxdesign/core/Slider";
import { SettingContainer } from "./SettingContainer";
import { ResetButton } from "./ResetButton";

interface SliderProps {
  value: number;
  onChange: (value: number) => void;
  min: number;
  max: number;
  step?: number;
  disabled?: boolean;
  label: string;
  description: string;
  grouped?: boolean;
  showValue?: boolean;
  formatValue?: (value: number) => string;
  onReset?: () => void;
  isResetting?: boolean;
}

export const Slider: React.FC<SliderProps> = ({
  value,
  onChange,
  min,
  max,
  step = 0.01,
  disabled = false,
  label,
  description,
  grouped = false,
  showValue = true,
  formatValue = (v) => v.toFixed(2),
  onReset,
  isResetting = false,
}) => {
  const { t } = useTranslation();

  return (
    <SettingContainer
      title={label}
      description={description}
      grouped={grouped}
      layout="horizontal"
      disabled={disabled}
    >
      <div className="flex h-control w-full items-center gap-2">
        <AstryxSlider
          label={label}
          isLabelHidden
          value={value}
          min={min}
          max={max}
          step={step}
          isDisabled={disabled}
          formatValue={formatValue}
          // The value is printed beside the track, never in a tooltip, so a
          // drag shows the number where it settles.
          valueDisplay="none"
          onChange={onChange}
          width="100%"
        />
        {showValue && (
          <span className="w-12 shrink-0 text-end text-sm font-medium tabular-nums text-[var(--color-text-secondary)]">
            {formatValue(value)}
          </span>
        )}
        {onReset && (
          <ResetButton
            onClick={onReset}
            disabled={disabled || isResetting}
            ariaLabel={`${t("common.reset")}: ${label}`}
          />
        )}
      </div>
    </SettingContainer>
  );
};
