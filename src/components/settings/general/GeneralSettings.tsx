import React from "react";
import { useTranslation } from "react-i18next";
import { MicrophoneSelector } from "../MicrophoneSelector";
import { ChannelSelector } from "../ChannelSelector";
import { PreferBuiltinMicrophone } from "../PreferBuiltinMicrophone";
import { ShortcutInput } from "../ShortcutInput";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { SettingsPage } from "../../ui/SettingsPage";
import { OutputDeviceSelector } from "../OutputDeviceSelector";
import { AudioFeedback } from "../AudioFeedback";
import { useSettings } from "../../../hooks/useSettings";
import { VolumeSlider } from "../VolumeSlider";
import { MuteWhileRecording } from "../MuteWhileRecording";
import { MediaDuringDictation } from "../MediaDuringDictation";
import { LanguageSelector } from "../LanguageSelector";
import { AppLanguageSelector } from "../AppLanguageSelector";
import { ThemeSelector } from "../ThemeSelector";
import { AccentColorSelector } from "../AccentColorSelector";
import { isWindows } from "@/lib/platform";

export const GeneralSettings: React.FC = () => {
  const { t } = useTranslation();
  const { audioFeedbackEnabled } = useSettings();
  return (
    <SettingsPage label={t("sidebar.general")}>
      <SettingsGroup title={t("settings.general.groups.appearance")}>
        <AppLanguageSelector grouped={true} />
        <ThemeSelector grouped={true} />
        <AccentColorSelector grouped={true} />
      </SettingsGroup>
      <SettingsGroup title={t("settings.general.title")}>
        <ShortcutInput shortcutId="transcribe" grouped={true} />
        <ShortcutInput shortcutId="transcribe_raw" grouped={true} />
        <ShortcutInput shortcutId="cancel" grouped={true} />
        <ShortcutInput shortcutId="paste_last" grouped={true} />
        <ShortcutInput shortcutId="paste_history" grouped={true} />
        <LanguageSelector grouped={true} supportsLanguageDetection={true} />
      </SettingsGroup>
      <SettingsGroup title={t("settings.sound.title")}>
        <MicrophoneSelector grouped={true} />
        <ChannelSelector grouped={true} />
        <PreferBuiltinMicrophone grouped={true} />
        <MuteWhileRecording grouped={true} />
        {!isWindows && <MediaDuringDictation grouped={true} />}
        <AudioFeedback grouped={true} />
        <OutputDeviceSelector grouped={true} disabled={!audioFeedbackEnabled} />
        <VolumeSlider disabled={!audioFeedbackEnabled} />
      </SettingsGroup>
    </SettingsPage>
  );
};
