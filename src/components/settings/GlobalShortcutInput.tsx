import React, { useCallback, useEffect, useState, useRef } from "react";
import { useTranslation } from "react-i18next";
import {
  getKeyName,
  getMouseButtonName,
  formatKeyCombination,
  normalizeKey,
  type KeyLabels,
} from "../../lib/utils/keyboard";
import { useKeyNames } from "../../hooks/useKeyNames";
import { ResetButton } from "../ui/ResetButton";
import {
  FIELD_INTERACTIVE_CLASSES,
  FIELD_SIZE_CLASSES,
  FIELD_SURFACE_CLASSES,
} from "../ui/controlClasses";
import { SettingContainer } from "../ui/SettingContainer";
import { useSettings } from "../../hooks/useSettings";
import { useShortcutCaptureStore } from "../../stores/shortcutCaptureStore";
import {
  readKeyLabels,
  readRecordedKeys,
  readShortcutErrors,
} from "./nativeReads";
import { type RecordedKeys, type ShortcutRegistrationError } from "@/bindings";
import { isWindows } from "@/lib/platform";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";

const MODIFIER_KEYS = new Set(["ctrl", "option", "shift", "command"]);

// macOS records the physical key under its own name and needs no layout read
// to do so; only Windows waits for one (`recordedKeys`).
const PHYSICAL_KEYS: RecordedKeys = { names: {}, unusable: [] };
const NO_LAYOUT_READ_YET: RecordedKeys | null = isWindows
  ? null
  : PHYSICAL_KEYS;

// Read from the event flags rather than tracked keydowns, so a key whose
// keyup was swallowed can never linger in the recorded shortcut.
const modifiersHeld = (
  e: Pick<KeyboardEvent, "ctrlKey" | "altKey" | "shiftKey" | "metaKey">,
): string[] =>
  [
    e.ctrlKey && "ctrl",
    e.altKey && "option",
    e.shiftKey && "shift",
    e.metaKey && "command",
  ].filter((modifier): modifier is string => Boolean(modifier));

interface GlobalShortcutInputProps {
  grouped?: boolean;
  shortcutId: string;
  disabled?: boolean;
}

export const GlobalShortcutInput: React.FC<GlobalShortcutInputProps> = ({
  grouped = false,
  shortcutId,
  disabled = false,
}) => {
  const { t } = useTranslation();
  const keyNames = useKeyNames();
  const { getSetting, updateBinding, resetBinding, isUpdating, isLoading } =
    useSettings();
  const [heldModifiers, setHeldModifiers] = useState<string[]>([]);
  const {
    capturingId,
    begin: beginCapture,
    end: endCapture,
  } = useShortcutCaptureStore();
  const editingShortcutId = capturingId === shortcutId ? shortcutId : null;
  const [originalBinding, setOriginalBinding] = useState<string>("");
  const [registrationError, setRegistrationError] =
    useState<ShortcutRegistrationError>();
  const [keyLabels, setKeyLabels] = useState<KeyLabels>({});
  // The name to save for a pressed key, by the key's own name: on Windows,
  // the virtual key the layout puts there, which the shortcut fires on.
  // Null until the layout read for this capture answers (Windows only).
  const recordedKeys = useRef<RecordedKeys | null>(NO_LAYOUT_READ_YET);
  // Counts layout reads, so an older read never overwrites a newer one.
  const layoutReads = useRef(0);
  const shortcutRefs = useRef<Map<string, HTMLElement | null>>(new Map());
  // The optimistic update re-attaches the key listeners while the first
  // combo is still being saved; a second combo then must not start another.
  const committing = useRef(false);

  const bindings = getSetting("bindings") || {};

  useEffect(() => {
    let active = true;
    const refresh = () =>
      readShortcutErrors()
        .then((errors) => {
          if (active) setRegistrationError(errors[shortcutId]);
        })
        .catch(() => undefined);
    void refresh();
    const unlisten = listen("shortcut-registration-errors-changed", refresh);
    return () => {
      active = false;
      void unlisten.then((fn) => fn());
    };
  }, [shortcutId]);

  // Shortcuts name keys after a US keyboard; show what the user's layout
  // prints on them instead. macOS reads it once, at mount. On Windows it can
  // change while Settings stay open, so it is read again when a capture
  // starts and when the window comes back.
  const readLayout = useCallback(() => {
    const read = ++layoutReads.current;
    readKeyLabels()
      .then((labels) => {
        if (read === layoutReads.current) setKeyLabels(labels);
      })
      .catch(() => undefined);
    if (!isWindows) return;
    readRecordedKeys()
      // The backend answers no names when it cannot read the layout too.
      .catch((): RecordedKeys => PHYSICAL_KEYS)
      .then((keys) => {
        if (read === layoutReads.current) recordedKeys.current = keys;
      });
  }, []);

  useEffect(() => {
    readLayout();
    const readIfShown = () => {
      if (document.visibilityState === "visible") readLayout();
    };
    if (isWindows) {
      window.addEventListener("focus", readLayout);
      document.addEventListener("visibilitychange", readIfShown);
    }
    return () => {
      // Answers still on their way are dropped.
      layoutReads.current++;
      window.removeEventListener("focus", readLayout);
      document.removeEventListener("visibilitychange", readIfShown);
    };
  }, [readLayout]);

  useEffect(() => () => endCapture(shortcutId), [shortcutId, endCapture]);

  useEffect(() => {
    if (editingShortcutId === null) return;

    let cleanup = false;
    // The most modifiers held together, for a modifier-only chord.
    let chord: string[] = [];

    const cancelRecording = () => {
      endCapture(editingShortcutId);
      setHeldModifiers([]);
      setOriginalBinding("");
    };

    const commit = async (newShortcut: string) => {
      if (!bindings[editingShortcutId]) return;
      committing.current = true;
      try {
        await updateBinding(editingShortcutId, newShortcut);
      } catch (error) {
        console.error("Failed to change binding:", error);
        toast.error(
          t("settings.general.shortcut.errors.set", {
            error: String(error),
          }),
        );

        if (originalBinding) {
          try {
            await updateBinding(editingShortcutId, originalBinding);
          } catch (resetError) {
            console.error("Failed to reset binding:", resetError);
            toast.error(t("settings.general.shortcut.errors.reset"));
          }
        }
      }

      // Re-registers all bindings (the one just committed is already
      // registered; re-registering it fails cleanly and is ignored)
      committing.current = false;
      endCapture(editingShortcutId);
      setHeldModifiers([]);
      setOriginalBinding("");
    };

    // The shortcut is committed on the main key's keydown, as native macOS
    // recorders do: while Command is held, WebKit never delivers the other
    // keys' keyup, so waiting for every key to be released never ends.
    const handleKeyDown = (e: KeyboardEvent) => {
      if (cleanup) return;
      if (e.repeat) return;
      e.preventDefault();
      if (committing.current) return;
      // Before the layout read answers, the key's name is unknown.
      const recorded = recordedKeys.current;
      if (!recorded) return;

      const pressed = normalizeKey(getKeyName(e));
      const key = recorded.names[pressed] ?? pressed;
      const modifiers = modifiersHeld(e);
      if (MODIFIER_KEYS.has(key)) {
        setHeldModifiers(modifiers);
        if (modifiers.length >= chord.length) chord = modifiers;
        return;
      }

      cleanup = true;
      // A bare Escape abandons the edit, as in native macOS shortcut
      // recorders, instead of becoming a global key taken from every app.
      if (key === "esc" && modifiers.length === 0) {
        cancelRecording();
        return;
      }
      // Saved under its own name, the shortcut would fire on another key.
      if (recorded.unusable.includes(pressed)) {
        toast.error(t("settings.general.shortcut.errors.unusableKey"));
        cancelRecording();
        return;
      }
      void commit([...modifiers, key].join("+"));
    };

    // Windows also binds a chord of two or more modifiers alone, such as the
    // default Ctrl+Win: it is committed once every key is released, since no
    // main key arrives.
    const handleKeyUp = (e: KeyboardEvent) => {
      if (cleanup) return;
      e.preventDefault();
      if (!recordedKeys.current) return;
      const modifiers = modifiersHeld(e);
      setHeldModifiers(modifiers);
      if (isWindows && modifiers.length === 0 && chord.length >= 2) {
        cleanup = true;
        void commit(chord.join("+"));
      }
    };

    const handleMouseDown = (e: MouseEvent) => {
      const button = getMouseButtonName(e.button);
      if (!button) return;
      e.preventDefault();
      e.stopPropagation();
      if (cleanup || committing.current) return;
      cleanup = true;
      const modifiers = modifiersHeld(e);
      void commit([...modifiers, button].join("+"));
    };

    const suppressMouseButtonAction = (e: MouseEvent) => {
      if (!getMouseButtonName(e.button)) return;
      e.preventDefault();
      e.stopPropagation();
    };

    const handleClickOutside = async (e: MouseEvent) => {
      if (cleanup) return;
      const activeElement = shortcutRefs.current.get(editingShortcutId);
      if (activeElement && !activeElement.contains(e.target as Node)) {
        cancelRecording();
      }
    };

    // On macOS, WKWebView does not forward side mouse buttons (buttonNumber >= 3)
    // to DOM `mousedown`, so a local AppKit monitor emits them while capturing.
    const unlistenMouseCapture = listen<string>(
      "mouse-shortcut-captured",
      (event) => {
        if (cleanup || committing.current) return;
        cleanup = true;
        void commit(event.payload);
      },
    );

    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("keyup", handleKeyUp);
    window.addEventListener("mousedown", handleMouseDown, true);
    window.addEventListener("mouseup", suppressMouseButtonAction, true);
    window.addEventListener("auxclick", suppressMouseButtonAction, true);
    window.addEventListener("click", handleClickOutside);

    return () => {
      cleanup = true;
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("keyup", handleKeyUp);
      window.removeEventListener("mousedown", handleMouseDown, true);
      window.removeEventListener("mouseup", suppressMouseButtonAction, true);
      window.removeEventListener("auxclick", suppressMouseButtonAction, true);
      window.removeEventListener("click", handleClickOutside);
      void unlistenMouseCapture.then((fn) => fn());
    };
  }, [editingShortcutId, bindings, originalBinding, updateBinding, endCapture]);

  const startRecording = (id: string) => {
    if (editingShortcutId === id) return;

    setOriginalBinding(bindings[id]?.current_binding || "");
    setHeldModifiers([]);
    if (isWindows) {
      recordedKeys.current = null;
      readLayout();
    }
    // Suspends all bindings so no shortcut fires (or swallows the
    // keystrokes) while keys are being recorded
    beginCapture(id);
  };

  const handleReset = async () => {
    try {
      await resetBinding(shortcutId);
    } catch (error) {
      toast.error(
        t("settings.general.shortcut.errors.set", { error: String(error) }),
      );
    }
  };

  const formatCurrentKeys = (): string => {
    if (heldModifiers.length === 0)
      return t("settings.general.shortcut.pressKeys");

    return formatKeyCombination(heldModifiers.join("+"), keyLabels, keyNames);
  };

  const setShortcutRef = (id: string, ref: HTMLElement | null) => {
    shortcutRefs.current.set(id, ref);
  };

  if (isLoading) {
    return (
      <SettingContainer
        title={t("settings.general.shortcut.title")}
        description={t("settings.general.shortcut.description")}
        grouped={grouped}
      >
        <div className="text-sm text-mid-gray">
          {t("settings.general.shortcut.loading")}
        </div>
      </SettingContainer>
    );
  }

  if (Object.keys(bindings).length === 0) {
    return (
      <SettingContainer
        title={t("settings.general.shortcut.title")}
        description={t("settings.general.shortcut.description")}
        grouped={grouped}
      >
        <div className="text-sm text-mid-gray">
          {t("settings.general.shortcut.none")}
        </div>
      </SettingContainer>
    );
  }

  const binding = bindings[shortcutId];
  if (!binding) {
    return (
      <SettingContainer
        title={t("settings.general.shortcut.title")}
        description={t("settings.general.shortcut.notFound")}
        grouped={grouped}
      >
        <div className="text-sm text-mid-gray">
          {t("settings.general.shortcut.none")}
        </div>
      </SettingContainer>
    );
  }

  const translatedName = t(
    `settings.general.shortcut.bindings.${shortcutId}.name`,
    binding.name,
  );
  const translatedDescription = t(
    `settings.general.shortcut.bindings.${shortcutId}.description`,
    binding.description,
  );

  return (
    <SettingContainer
      title={translatedName}
      description={translatedDescription}
      grouped={grouped}
      disabled={disabled}
      layout="horizontal"
    >
      <div className="flex min-w-0 flex-col gap-1">
        <div className="flex min-w-0 items-center gap-1">
          {editingShortcutId === shortcutId ? (
            <div
              ref={(ref) => setShortcutRef(shortcutId, ref)}
              role="status"
              aria-live="polite"
              data-control="field"
              className={`${FIELD_SIZE_CLASSES} flex min-w-0 flex-1 items-center border-[var(--color-accent)] bg-[var(--color-accent-muted)] outline-2 outline-offset-2 outline-[var(--focus-outline-color)]`}
            >
              <span className="truncate">{formatCurrentKeys()}</span>
            </div>
          ) : (
            <button
              type="button"
              aria-label={`${translatedName}: ${t("settings.general.shortcut.pressKeys")}`}
              disabled={disabled || isUpdating(`binding_${shortcutId}`)}
              data-control="field"
              className={`${FIELD_SIZE_CLASSES} ${FIELD_SURFACE_CLASSES} min-w-0 flex-1 cursor-pointer truncate ${FIELD_INTERACTIVE_CLASSES} disabled:cursor-not-allowed disabled:opacity-50`}
              onClick={(event) => {
                event.stopPropagation();
                startRecording(shortcutId);
              }}
            >
              {binding.current_binding
                ? formatKeyCombination(
                    binding.current_binding,
                    keyLabels,
                    keyNames,
                  )
                : t("settings.general.shortcut.notSet")}
            </button>
          )}
          <ResetButton
            className="shrink-0"
            onClick={handleReset}
            disabled={isUpdating(`binding_${shortcutId}`)}
            ariaLabel={`${t("common.reset")}: ${translatedName}`}
          />
        </div>
        {registrationError && (
          <p
            role="alert"
            className="text-end text-xs text-red-600 dark:text-red-400"
          >
            {registrationError === "used_by_another_action"
              ? t("settings.general.shortcut.errors.usedByAnotherAction")
              : t("settings.general.shortcut.errors.registrationFailed")}
          </p>
        )}
      </div>
    </SettingContainer>
  );
};
