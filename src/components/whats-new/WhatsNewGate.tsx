import React, { useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { useSettingsValue } from "../../hooks/useSettings";
import { useSettingsStore } from "../../stores/settingsStore";
import { findReleaseNoteToShow } from "./releaseNotes";
import type { ReleaseNote } from "./releaseNotes";
import { LazyWhatsNewModal } from "./LazyWhatsNewModal";

export const WhatsNewGate: React.FC = () => {
  const { show, lastSeenVersion } = useSettingsValue((settings) => ({
    show: settings?.show_whats_new_on_update === true,
    lastSeenVersion: settings?.whats_new_last_seen_version ?? "",
  }));
  const updateSetting = useSettingsStore((state) => state.updateSetting);
  const [note, setNote] = useState<ReleaseNote | null>(null);
  const [isOpen, setIsOpen] = useState(false);
  const dismissedVersionRef = useRef<string | null>(null);

  useEffect(() => {
    if (!show) {
      setIsOpen(false);
      setNote(null);
      return;
    }

    let cancelled = false;

    const loadReleaseNote = async () => {
      try {
        const currentVersion = await getVersion();
        if (cancelled) return;

        const releaseNote = await findReleaseNoteToShow({
          currentVersion,
          lastSeenVersion,
        });
        if (cancelled) return;

        if (
          !releaseNote ||
          dismissedVersionRef.current === releaseNote.version
        ) {
          setIsOpen(false);
          setNote(null);
          return;
        }

        setNote(releaseNote);
        setIsOpen(true);
      } catch (error) {
        console.error("Failed to load release notes:", error);
      }
    };

    void loadReleaseNote();

    return () => {
      cancelled = true;
    };
  }, [show, lastSeenVersion]);

  const dismiss = () => {
    if (!note) return;

    dismissedVersionRef.current = note.version;
    setIsOpen(false);
    void updateSetting("whats_new_last_seen_version", note.version);
  };

  if (!note) return null;

  return <LazyWhatsNewModal note={note} open={isOpen} onDismiss={dismiss} />;
};
