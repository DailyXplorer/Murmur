import React from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { ToggleSwitch } from "../ui/ToggleSwitch";
import { useSettings } from "../../hooks/useSettings";

interface PreferBuiltinMicrophoneProps {
  grouped?: boolean;
}

export const PreferBuiltinMicrophone: React.FC<PreferBuiltinMicrophoneProps> =
  React.memo(({ grouped = false }) => {
    const { t } = useTranslation();
    const { getSetting, updateSetting, isUpdating } = useSettings();

    const preferBuiltin = getSetting("prefer_builtin_microphone") ?? true;
    const selectedMicrophone = getSetting("selected_microphone");
    const usingDefaultMicrophone =
      !selectedMicrophone ||
      selectedMicrophone === "Default" ||
      selectedMicrophone === "default";

    const handleChange = async (enabled: boolean) => {
      if (!(await updateSetting("prefer_builtin_microphone", enabled))) {
        toast.error(t("settings.sound.microphone.changeFailed"));
      }
    };

    return (
      <ToggleSwitch
        checked={preferBuiltin}
        onChange={handleChange}
        disabled={!usingDefaultMicrophone}
        isUpdating={isUpdating("prefer_builtin_microphone")}
        label={t("settings.sound.preferBuiltinMicrophone.label")}
        description={t("settings.sound.preferBuiltinMicrophone.description")}
        grouped={grouped}
      />
    );
  });

PreferBuiltinMicrophone.displayName = "PreferBuiltinMicrophone";
