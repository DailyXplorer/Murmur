import { useEffect } from "react";
import { useShallow } from "zustand/react/shallow";
import { useSettingsStore } from "../stores/settingsStore";
import type { AppSettings as Settings, AudioDevice } from "@/bindings";

interface UseSettingsReturn {
  settings: Settings | null;
  isLoading: boolean;
  isUpdating: (key: string) => boolean;
  audioDevices: AudioDevice[];
  outputDevices: AudioDevice[];
  audioFeedbackEnabled: boolean;

  updateSetting: <K extends keyof Settings>(
    key: K,
    value: Settings[K],
  ) => Promise<boolean>;
  resetSetting: (key: keyof Settings) => Promise<boolean>;
  refreshSettings: () => Promise<void>;
  refreshAudioDevices: () => Promise<void>;
  refreshOutputDevices: () => Promise<void>;

  updateBinding: (id: string, binding: string) => Promise<void>;
  resetBinding: (id: string) => Promise<void>;

  getSetting: <K extends keyof Settings>(key: K) => Settings[K] | undefined;
}

/** Loads the settings the first time a component needs them. */
const useLoadedSettings = () => {
  const isLoading = useSettingsStore((state) => state.isLoading);
  const initialize = useSettingsStore((state) => state.initialize);
  useEffect(() => {
    if (isLoading) void initialize();
  }, [initialize, isLoading]);
};

/**
 * What `select` reads from the settings. The component renders again when that
 * changes, not at every change of any setting as with `useSettings`: use it in
 * what stays on screen around the pages.
 */
export const useSettingsValue = <Value>(
  select: (settings: Settings | null) => Value,
): Value => {
  useLoadedSettings();
  return useSettingsStore(useShallow((state) => select(state.settings)));
};

export const useSettings = (): UseSettingsReturn => {
  const store = useSettingsStore();
  useLoadedSettings();

  return {
    settings: store.settings,
    isLoading: store.isLoading,
    isUpdating: store.isUpdatingKey,
    audioDevices: store.audioDevices,
    outputDevices: store.outputDevices,
    audioFeedbackEnabled: store.settings?.audio_feedback || false,
    updateSetting: store.updateSetting,
    resetSetting: store.resetSetting,
    refreshSettings: store.refreshSettings,
    refreshAudioDevices: store.refreshAudioDevices,
    refreshOutputDevices: store.refreshOutputDevices,
    updateBinding: store.updateBinding,
    resetBinding: store.resetBinding,
    getSetting: store.getSetting,
  };
};
