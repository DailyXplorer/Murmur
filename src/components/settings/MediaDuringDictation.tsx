import React from "react";
import { useTranslation } from "react-i18next";
import { Dropdown, type DropdownOption } from "../ui/Dropdown";
import { SettingContainer } from "../ui/SettingContainer";
import { useSettings } from "@/hooks/useSettings";
import type { MediaBehavior } from "@/bindings";

interface MediaDuringDictationProps {
  grouped?: boolean;
}

const OPTIONS: MediaBehavior[] = ["off", "pause", "lower_volume"];

export const MediaDuringDictation: React.FC<MediaDuringDictationProps> =
  React.memo(({ grouped = false }) => {
    const { t } = useTranslation();
    const { getSetting, updateSetting, isUpdating } = useSettings();

    const selected = (getSetting("media_during_dictation") ??
      "off") as MediaBehavior;

    const options: DropdownOption[] = OPTIONS.map((value) => ({
      value,
      label: t(`settings.sound.mediaDuringDictation.options.${value}`),
    }));

    return (
      <SettingContainer
        title={t("settings.sound.mediaDuringDictation.title")}
        description={t("settings.sound.mediaDuringDictation.description")}
        grouped={grouped}
      >
        <Dropdown
          options={options}
          selectedValue={selected}
          onSelect={(value) =>
            updateSetting("media_during_dictation", value as MediaBehavior)
          }
          disabled={isUpdating("media_during_dictation")}
        />
      </SettingContainer>
    );
  });

MediaDuringDictation.displayName = "MediaDuringDictation";
