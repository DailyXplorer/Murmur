import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { commands } from "@/bindings";
import { useSettings } from "../../hooks/useSettings";
import { Button } from "../ui/Button";
import { ToggleSwitch } from "../ui/ToggleSwitch";

export function MeetingCalendar() {
  const { t } = useTranslation();
  const { getSetting, refreshSettings } = useSettings();
  const [busy, setBusy] = useState(false);
  const [denied, setDenied] = useState(false);
  const enabled = getSetting("meeting_calendar") ?? false;

  useEffect(() => {
    let current = true;
    const check = async () => {
      const status = await commands.meetingCalendarAccess();
      if (current) setDenied(status < 0);
    };
    void check();
    window.addEventListener("focus", check);
    return () => {
      current = false;
      window.removeEventListener("focus", check);
    };
  }, []);

  const change = async (value: boolean) => {
    setBusy(true);
    try {
      const result = await commands.changeMeetingCalendarSetting(value);
      if (result.status === "error") throw new Error(result.error);
      setDenied(value && !result.data);
      await refreshSettings();
    } catch {
      toast.error(t("meetings.calendar.error"));
    } finally {
      setBusy(false);
    }
  };

  const open = async () => {
    const result = await commands.openCalendarPrivacySettings();
    if (result.status === "error") toast.error(t("meetings.calendar.error"));
  };

  return (
    <ToggleSwitch
      label={t("meetings.calendar.label")}
      description={t("meetings.calendar.description")}
      grouped
      checked={!denied && enabled}
      isUpdating={busy}
      onChange={(value) => void change(value)}
      detail={
        denied && (
          <Button size="chip" onClick={() => void open()}>
            {t("meetings.calendar.open")}
          </Button>
        )
      }
    />
  );
}
