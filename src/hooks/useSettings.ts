import { useEffect, useState } from "react";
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

type State = ReturnType<typeof useSettingsStore.getState>;

/**
 * The settings for one component, which remembers what the component read. A
 * page holds dozens of rows and each reads one or two settings: when all of
 * them listened to the whole store, a click on one switch drew the page again
 * three times, and a slider drew it at each step.
 */
class SettingsReader implements UseSettingsReturn {
  private readonly reads = new Map<string, (state: State) => unknown>();
  private last: State | null = null;

  /** The state of the store, the same one as long as nothing read changed. */
  readonly select = (state: State): State => {
    const { last } = this;
    if (last) {
      let changed = false;
      for (const read of this.reads.values()) {
        if (Object.is(read(last), read(state))) continue;
        changed = true;
        break;
      }
      if (!changed) return last;
    }
    this.last = state;
    return state;
  };

  private read<Value>(name: string, read: (state: State) => Value): Value {
    const state = useSettingsStore.getState();
    const value = read(state);
    if (!this.reads.has(name)) {
      this.reads.set(name, read);
      // It changed before anything here listened to it.
      if (this.last && !Object.is(read(this.last), value)) this.last = state;
    }
    return value;
  }

  readonly getSetting = <K extends keyof Settings>(key: K) =>
    this.read(`setting:${key}`, (state) => state.settings?.[key]);
  readonly isUpdating = (key: string) =>
    this.read(`updating:${key}`, (state) => state.isUpdating[key] || false);

  get settings() {
    return this.read("settings", (state) => state.settings);
  }
  get isLoading() {
    return this.read("isLoading", (state) => state.isLoading);
  }
  get audioDevices() {
    return this.read("audioDevices", (state) => state.audioDevices);
  }
  get outputDevices() {
    return this.read("outputDevices", (state) => state.outputDevices);
  }
  get audioFeedbackEnabled() {
    return this.getSetting("audio_feedback") || false;
  }

  readonly updateSetting = useSettingsStore.getState().updateSetting;
  readonly resetSetting = useSettingsStore.getState().resetSetting;
  readonly refreshSettings = useSettingsStore.getState().refreshSettings;
  readonly refreshAudioDevices =
    useSettingsStore.getState().refreshAudioDevices;
  readonly refreshOutputDevices =
    useSettingsStore.getState().refreshOutputDevices;
  readonly updateBinding = useSettingsStore.getState().updateBinding;
  readonly resetBinding = useSettingsStore.getState().resetBinding;
}

/**
 * The settings and what changes them. The component renders again when
 * something it read from the result changes, and only then: read it while
 * rendering, not from `useSettingsStore.getState()`.
 */
export const useSettings = (): UseSettingsReturn => {
  const [reader] = useState(() => new SettingsReader());
  useSettingsStore(reader.select);
  useLoadedSettings();
  return reader;
};
