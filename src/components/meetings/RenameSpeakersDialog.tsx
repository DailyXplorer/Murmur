import React, { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { commands, type MeetingSpeaker } from "@/bindings";
import { holdSettingsWindow } from "@/lib/holdSettingsWindow";
import { speakerColor } from "@/lib/meetings/speakerColors";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { Input } from "../ui/Input";

const MAX_NAME_LENGTH = 60;

interface RenameSpeakersDialogProps {
  meetingId: number;
  speakers: MeetingSpeaker[];
  /** The speaker whose field gets the focus, or `null` for the first. */
  focusKey: string | null;
  onClose: () => void;
  onSaved: () => void;
}

/** One field per speaker; a new name shows everywhere in the meeting. */
export const RenameSpeakersDialog: React.FC<RenameSpeakersDialogProps> = ({
  meetingId,
  speakers,
  focusKey,
  onClose,
  onSaved,
}) => {
  const { t } = useTranslation();
  // The summary can name speakers while this dialog is open. Only typed
  // changes belong to the draft, so untouched fields follow each reload.
  const [edits, setEdits] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const focusRef = useRef<HTMLInputElement>(null);

  const changed = speakers.filter(
    ({ key, name }) =>
      edits[key] !== undefined && edits[key].trim() !== name.trim(),
  );
  const valid = changed.every(({ key }) => edits[key].trim() !== "");

  const renameAll = async () => {
    setSaving(true);
    try {
      for (const { key } of changed) {
        const result = await commands.renameSpeaker(
          meetingId,
          key,
          edits[key].trim(),
        );
        if (result.status === "error") throw new Error(result.error);
      }
      onClose();
    } catch (error) {
      console.error("Failed to rename a speaker:", error);
      toast.error(t("meetings.renameDialog.error"));
    } finally {
      setSaving(false);
      onSaved();
    }
  };

  // One rename per command: closing the window mid-way must not drop the rest.
  const save = () => holdSettingsWindow(renameAll);

  const focusIndex = Math.max(
    0,
    speakers.findIndex(({ key }) => key === focusKey),
  );

  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t("meetings.renameDialog.title")}
      description={t("meetings.renameDialog.description")}
      closeLabel={t("common.close")}
      initialFocusRef={focusRef}
      footer={
        <>
          <Button onClick={onClose}>{t("meetings.cancel")}</Button>
          <Button
            disabled={saving || !valid || changed.length === 0}
            onClick={() => void save()}
          >
            {t("meetings.renameDialog.save")}
          </Button>
        </>
      }
    >
      <form
        className="space-y-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (valid && changed.length > 0 && !saving) void save();
        }}
      >
        {speakers.map((speaker, index) => (
          <label key={speaker.key} className="flex items-center gap-3">
            <span
              aria-hidden="true"
              className="size-2.5 shrink-0 rounded-full"
              style={{ backgroundColor: speakerColor(speaker.color_index) }}
            />
            <Input
              ref={index === focusIndex ? focusRef : undefined}
              className="flex-1"
              value={edits[speaker.key] ?? speaker.name}
              maxLength={MAX_NAME_LENGTH}
              aria-label={t("meetings.renameDialog.nameLabel", {
                name: speaker.default_name,
              })}
              onChange={(event) => {
                const next = { ...edits };
                const value = event.target.value;
                if (value === speaker.name) delete next[speaker.key];
                else next[speaker.key] = value;
                setEdits(next);
              }}
            />
          </label>
        ))}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
};
