import { commands } from "@/bindings";

// Rows mounted together ask for the same snapshot. Keyboard layout reads
// run on the native main thread. Share just this synchronous batch, never
// an outstanding reply across focus changes or a new shortcut capture.
function shareRead<T>(read: () => Promise<T>) {
  let batch: Promise<T> | undefined;
  return () => {
    if (!batch) {
      batch = read();
      queueMicrotask(() => {
        batch = undefined;
      });
    }
    return batch;
  };
}

export const readKeyLabels = shareRead(commands.getKeyLabels);
export const readRecordedKeys = shareRead(commands.getRecordedKeyNames);
export const readShortcutErrors = shareRead(
  commands.getShortcutRegistrationErrors,
);
export const readMeetingCapabilities = shareRead(
  commands.getMeetingCapabilities,
);
