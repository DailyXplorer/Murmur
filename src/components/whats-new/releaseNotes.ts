import { isWindows } from "../../lib/platform";
import { withoutWindowsSection } from "./platformNotes";

export interface ReleaseNote {
  version: string;
  markdown: string;
}

interface FindReleaseNoteOptions {
  currentVersion: string;
  lastSeenVersion: string;
}

// Each note is a file of its own, read when it is shown: the window opens
// without the text of every release so far.
const releaseNoteLoaders = import.meta.glob<string>(
  "../../content/release-notes/*.md",
  {
    import: "default",
    query: "?raw",
  },
);

const loadersByVersion = new Map<string, () => Promise<string>>();

const parseVersion = (version: string): [number, number, number] | null => {
  const normalized = version.trim().replace(/^v/i, "");
  const match = normalized.match(/^(\d+)\.(\d+)\.(\d+)/);
  if (!match) return null;

  return [Number(match[1]), Number(match[2]), Number(match[3])];
};

for (const [path, load] of Object.entries(releaseNoteLoaders)) {
  const match = path.match(/release-notes\/([^/]+)\.md$/);
  if (!match) continue;

  const version = match[1];

  if (!parseVersion(version)) continue;

  loadersByVersion.set(version, load);
}

const loadReleaseNote = async (
  version: string | undefined,
): Promise<ReleaseNote | null> => {
  const load =
    version === undefined ? undefined : loadersByVersion.get(version);
  if (version === undefined || !load) return null;
  const markdown = await load();
  return {
    version,
    markdown: isWindows ? withoutWindowsSection(markdown) : markdown,
  };
};

const compareVersions = (a: string, b: string) => {
  const parsedA = parseVersion(a);
  const parsedB = parseVersion(b);

  if (!parsedA || !parsedB) return 0;

  for (let index = 0; index < parsedA.length; index += 1) {
    if (parsedA[index] !== parsedB[index]) {
      return parsedA[index] - parsedB[index];
    }
  }

  return 0;
};

/** Versions with a note, newest first. */
const newestFirst = () =>
  Array.from(loadersByVersion.keys()).sort((a, b) => compareVersions(b, a));

export const findReleaseNoteToShow = async ({
  currentVersion,
  lastSeenVersion,
}: FindReleaseNoteOptions): Promise<ReleaseNote | null> => {
  if (!parseVersion(currentVersion)) return null;

  const hasValidLastSeenVersion = parseVersion(lastSeenVersion) !== null;
  return loadReleaseNote(
    newestFirst().find(
      (version) =>
        compareVersions(version, currentVersion) <= 0 &&
        (!hasValidLastSeenVersion ||
          compareVersions(version, lastSeenVersion) > 0),
    ),
  );
};

export const findLatestReleaseNote = (): Promise<ReleaseNote | null> =>
  loadReleaseNote(newestFirst()[0]);
