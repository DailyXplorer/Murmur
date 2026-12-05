import React from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import type { LearnWordsMode } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { Dropdown } from "../ui/Dropdown";
import { SettingContainer } from "../ui/SettingContainer";

export const LEARN_WORDS_MODES: LearnWordsMode[] = ["suggest", "auto", "off"];

export const LearnWords: React.FC<{ grouped?: boolean }> = React.memo(
  ({ grouped = false }) => {
    const { t } = useTranslation();
    const { getSetting, updateSetting, isUpdating } = useSettings();
    const mode = getSetting("learn_words_mode") ?? "suggest";

    const choose = async (next: LearnWordsMode) => {
      if (!(await updateSetting("learn_words_mode", next))) {
        toast.error(t("settings.transcription.learnWords.error"));
      }
    };

    return (
      <SettingContainer
        title={t("settings.transcription.learnWords.title")}
        description={t("settings.transcription.learnWords.description")}
        grouped={grouped}
      >
        <Dropdown
          options={LEARN_WORDS_MODES.map((value) => ({
            value,
            label: t(`settings.transcription.learnWords.options.${value}`),
          }))}
          selectedValue={mode}
          onSelect={(value) => void choose(value as LearnWordsMode)}
          disabled={isUpdating("learn_words_mode")}
        />
      </SettingContainer>
    );
  },
);
