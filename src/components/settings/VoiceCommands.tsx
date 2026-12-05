import React from "react";
import { useTranslation } from "react-i18next";
import { ToggleSwitch } from "../ui/ToggleSwitch";
import { useSettings } from "../../hooks/useSettings";

interface VoiceCommandsProps {
  grouped?: boolean;
}

export const VoiceCommands: React.FC<VoiceCommandsProps> = React.memo(
  ({ grouped = false }) => {
    const { t } = useTranslation();
    const { getSetting, updateSetting, isUpdating } = useSettings();

    return (
      <ToggleSwitch
        checked={getSetting("voice_commands_enabled") ?? false}
        onChange={(enabled) => updateSetting("voice_commands_enabled", enabled)}
        isUpdating={isUpdating("voice_commands_enabled")}
        label={t("settings.transcription.voiceCommands.title")}
        description={t("settings.transcription.voiceCommands.description")}
        grouped={grouped}
      />
    );
  },
);
