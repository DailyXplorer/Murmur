import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { readMeetingCapabilities } from "./nativeReads";
import { useSettings } from "../../hooks/useSettings";
import { Input } from "../ui/Input";
import { SettingContainer } from "../ui/SettingContainer";

/** The words, comma separated, as the field shows them. */
export const parseAlertWords = (text: string) =>
  text
    .split(",")
    .map((word) => word.replace(/\s+/g, " ").trim())
    .filter((word) => word !== "");

/** The words a muted meeting watches the call for: the user's name and a
 * few more. Only on a Mac that records system audio, where the meeting's
 * sound can be muted from the menu bar. Saved on Enter or blur. */
export const MeetingAlertWords: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const [supported, setSupported] = useState(false);
  const [draft, setDraft] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    void readMeetingCapabilities().then((capabilities) => {
      if (current) setSupported(capabilities.mute_with_alerts);
    });
    return () => {
      current = false;
    };
  }, []);

  const words = getSetting("meeting_alert_words") ?? [];
  const shown = words.join(", ");

  const commit = () => {
    if (draft === null) return;
    setDraft(null);
    const next = parseAlertWords(draft);
    if (next.join(", ") !== shown) {
      void updateSetting("meeting_alert_words", next);
    }
  };

  if (!supported) return null;
  return (
    <SettingContainer
      title={t("settings.advanced.meetingAlertWords.label")}
      description={t("settings.advanced.meetingAlertWords.description")}
      grouped={true}
      layout="horizontal"
    >
      <Input
        type="text"
        aria-label={t("settings.advanced.meetingAlertWords.label")}
        placeholder={t("settings.advanced.meetingAlertWords.placeholder")}
        value={draft ?? shown}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          // Enter and Escape belong to an input method while it composes.
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Enter") commit();
          else if (event.key === "Escape") setDraft(null);
        }}
        disabled={isUpdating("meeting_alert_words")}
        className="w-full"
      />
    </SettingContainer>
  );
};
