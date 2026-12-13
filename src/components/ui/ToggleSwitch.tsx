import React from "react";
import { Switch } from "@astryxdesign/core/Switch";
import { SettingContainer } from "./SettingContainer";

interface ToggleSwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  isUpdating?: boolean;
  label: string;
  description: string;
  /** Shown under the label, in the text column. */
  detail?: React.ReactNode;
  grouped?: boolean;
  tooltipPosition?: "top" | "bottom";
}

export const ToggleSwitch: React.FC<ToggleSwitchProps> = ({
  checked,
  onChange,
  disabled = false,
  isUpdating = false,
  label,
  description,
  detail,
  grouped = false,
  tooltipPosition = "top",
}) => {
  return (
    <SettingContainer
      title={label}
      description={description}
      detail={detail}
      grouped={grouped}
      disabled={disabled}
      tooltipPosition={tooltipPosition}
      controlWidth="fit"
    >
      <span className="inline-flex min-h-control items-center justify-end">
        {/* The row title names the setting; the switch repeats it for
            screen readers only. `isLoading` keeps it unclickable while a
            write is in flight, as `isUpdating` did. */}
        <Switch
          label={label}
          isLabelHidden
          value={checked}
          isDisabled={disabled}
          isLoading={isUpdating}
          onChange={(next) => onChange(next)}
        />
      </span>
    </SettingContainer>
  );
};
