// Writes src-tauri/src/local_models/pinned.rs: every file of the local
// models at a pinned Hugging Face commit, with its size and SHA-256.
//
//   bun scripts/generate-model-manifest.ts           rewrite the file
//   bun scripts/generate-model-manifest.ts --check   fail if it is stale
//
// The Core ML file sets copy FluidAudio 0.17.7 (`ModelHub.repoIncludeRule`):
// the compiled bundles each loader needs, plus the `.json` and `.txt` files
// at the repository root. Files kept in git rather than LFS have no SHA-256
// on Hugging Face, so they are fetched, checked against their git blob
// SHA-1, and hashed here.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";

type Source = {
  set: "APPLE_SILICON" | "INTEL_13" | "X86_64" | "WINDOWS";
  repo: string;
  commit: string;
  folder: string;
  /** FluidAudio pins this repository to `commit` and checks a marker. */
  fluidRevisionMarker: boolean;
  /** Not needed to dictate: fetched once the others are ready. */
  optional: boolean;
  /** Bundles (directories) or single files to take. */
  take: string[];
  /** Also take the `.json` and `.txt` files at the repository root. */
  rootMetadata: boolean;
};

const SOURCES: Source[] = [
  {
    set: "APPLE_SILICON",
    repo: "FluidInference/parakeet-ultra-coreml",
    commit: "95eaa59a39d4394f047a4dc5cce480388a60d1b6",
    folder: "parakeet-ultra",
    fluidRevisionMarker: false,
    optional: false,
    take: [
      "Preprocessor.mlmodelc",
      "Encoder.mlmodelc",
      "Decoder.mlmodelc",
      "JointDecisionv3.mlmodelc",
    ],
    rootMetadata: true,
  },
  {
    set: "APPLE_SILICON",
    repo: "FluidInference/speaker-diarization-coreml",
    // FluidAudio 0.17.7's `Repo.diarizer.revision`.
    commit: "df2625ac79a7ac6b65ad868fee6d80f320da4232",
    folder: "speaker-diarization",
    fluidRevisionMarker: true,
    optional: false,
    take: [
      "Segmentation.mlmodelc",
      "FBank.mlmodelc",
      "Embedding.mlmodelc",
      "PldaRho.mlmodelc",
    ],
    rootMetadata: true,
  },
  {
    set: "APPLE_SILICON",
    // Custom-word boosting in dictation (FluidAudio's CTC keyword
    // spotting). English only; the CTC head is not used.
    repo: "FluidInference/parakeet-ctc-110m-coreml",
    commit: "accdafd8cf8a2ff1cabe3c11e54416b405d409aa",
    folder: "parakeet-ctc-110m-coreml",
    fluidRevisionMarker: false,
    optional: true,
    take: [
      "AudioEncoder.mlmodelc",
      "MelSpectrogram.mlmodelc",
      "tokenizer.json",
      "vocab.json",
    ],
    rootMetadata: false,
  },
  {
    set: "INTEL_13",
    repo: "handy-computer/parakeet-ultra-gguf",
    commit: "a1539be1b849ea7463b88343e5277b373d0c4ea9",
    folder: "parakeet-ultra",
    fluidRevisionMarker: false,
    optional: false,
    take: ["parakeet-ultra-Q8_0.gguf"],
    rootMetadata: false,
  },
  // Keep the recognizer identical on both CPU platforms. Windows
  // downloads its optional speaker weights separately.
  ...(["X86_64", "WINDOWS"] as const).map((set) => ({
    set,
    repo: "handy-computer/cohere-transcribe-2.0-nano-gguf",
    commit: "e964315c3683c5c767418452ccce0819f455ac11",
    folder: "cohere-transcribe-2.0-nano",
    fluidRevisionMarker: false,
    optional: false,
    take: ["cohere-transcribe-2.0-nano-Q8_0.gguf"],
    rootMetadata: false,
  })),
  // pyannote Community-1 (CC-BY-4.0), the speaker model the Mac runs through
  // FluidAudio, as ONNX files for the CPU: tells the voices of a meeting
  // apart, any number of them. Not needed to dictate, so optional. The three
  // sources share the folder `pyannote`.
  {
    set: "WINDOWS",
    // The segmentation network, exported from the Community-1 weights.
    repo: "altunenes/speaker-diarization-community-1-onnx",
    commit: "e2e09da94ae093a56cd5a60a09b138ae3da1959c",
    folder: "pyannote",
    fluidRevisionMarker: false,
    optional: true,
    take: ["segmentation-community-1.onnx"],
    rootMetadata: false,
  },
  {
    set: "WINDOWS",
    // The embedding network split before its statistics pooling, so the
    // pooling can weigh each frame by one speaker's activity, as the Core ML
    // model does: the encoder, and the weight and bias of the last layer.
    repo: "welcomyou/pyannote-community-1-onnx-split",
    commit: "cde44c2db938c8abb755853b9a87cb3179c47803",
    folder: "pyannote",
    fluidRevisionMarker: false,
    optional: true,
    take: [
      "embedding_encoder.onnx",
      "resnet_seg_1_weight.npy",
      "resnet_seg_1_bias.npy",
    ],
    rootMetadata: false,
  },
  {
    set: "WINDOWS",
    // The PLDA constants, the files the Mac pins in the Core ML source above.
    repo: "FluidInference/speaker-diarization-coreml",
    commit: "df2625ac79a7ac6b65ad868fee6d80f320da4232",
    folder: "pyannote",
    fluidRevisionMarker: false,
    optional: true,
    take: ["plda-parameters.json", "xvector-transform.json"],
    rootMetadata: false,
  },
];

type TreeEntry = {
  type: "file" | "directory";
  oid: string;
  size: number;
  path: string;
  lfs?: { oid: string; size: number };
};

type ManifestFile = { path: string; size: number; sha256: string };

const root = path.resolve(import.meta.dir, "..");
const output = path.join(root, "src-tauri/src/local_models/pinned.rs");

async function tree(source: Source): Promise<TreeEntry[]> {
  const url = `https://huggingface.co/api/models/${source.repo}/tree/${source.commit}?recursive=true`;
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return (await response.json()) as TreeEntry[];
}

function taken(source: Source, file: string): boolean {
  if (source.take.some((item) => file === item || file.startsWith(`${item}/`)))
    return true;
  return (
    source.rootMetadata &&
    !file.includes("/") &&
    (file.endsWith(".json") || file.endsWith(".txt"))
  );
}

async function sha256OfGitFile(
  source: Source,
  entry: TreeEntry,
): Promise<string> {
  const url = `https://huggingface.co/${source.repo}/resolve/${source.commit}/${entry.path}`;
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  const blob = createHash("sha1")
    .update(`blob ${bytes.length}\0`)
    .update(bytes)
    .digest("hex");
  if (bytes.length !== entry.size || blob !== entry.oid) {
    throw new Error(`${source.repo}/${entry.path} does not match its git blob`);
  }
  return createHash("sha256").update(bytes).digest("hex");
}

async function files(source: Source): Promise<ManifestFile[]> {
  const entries = (await tree(source)).filter(
    (entry) => entry.type === "file" && taken(source, entry.path),
  );
  for (const item of source.take) {
    if (
      !entries.some(
        (entry) => entry.path === item || entry.path.startsWith(`${item}/`),
      )
    ) {
      throw new Error(`${source.repo} has no ${item} at ${source.commit}`);
    }
  }
  const result: ManifestFile[] = [];
  for (const entry of entries) {
    const sha256 = entry.lfs
      ? entry.lfs.oid
      : await sha256OfGitFile(source, entry);
    result.push({ path: entry.path, size: entry.size, sha256 });
  }
  return result.sort((a, b) => a.path.localeCompare(b.path));
}

function rustSource(source: Source, list: ManifestFile[]): string {
  const lines = list.map(
    (file) =>
      `            ModelFile {\n                path: ${JSON.stringify(file.path)},\n                size: ${file.size},\n                sha256: "${file.sha256}",\n            },`,
  );
  return [
    "    Source {",
    `        repo: ${JSON.stringify(source.repo)},`,
    `        commit: "${source.commit}",`,
    `        folder: ${JSON.stringify(source.folder)},`,
    `        fluid_revision_marker: ${source.fluidRevisionMarker},`,
    `        optional: ${source.optional},`,
    "        files: &[",
    ...lines,
    "        ],",
    "    },",
  ].join("\n");
}

const sets = new Map<string, string[]>();
for (const source of SOURCES) {
  const list = await files(source);
  sets.set(source.set, [
    ...(sets.get(source.set) ?? []),
    rustSource(source, list),
  ]);
}

const unformatted = [
  "// Generated by `bun scripts/generate-model-manifest.ts`. Do not edit.",
  "",
  "use super::manifest::{ModelFile, Source};",
  "",
  ...[...sets].flatMap(([name, sources]) => [
    `pub const ${name}: &[Source] = &[`,
    ...sources,
    "];",
    "",
  ]),
].join("\n");

// As `cargo fmt` leaves it, so the format check and `--check` agree.
const rustfmt = Bun.spawnSync(
  ["rustfmt", "--edition", "2021", "--emit", "stdout"],
  {
    cwd: path.join(root, "src-tauri"),
    stdin: Buffer.from(unformatted),
  },
);
if (rustfmt.exitCode !== 0) {
  throw new Error(`rustfmt failed: ${rustfmt.stderr.toString()}`);
}
const generated = rustfmt.stdout.toString();

if (process.argv.includes("--check")) {
  if (readFileSync(output, "utf8") !== generated) {
    console.error(
      "pinned.rs is stale: run bun scripts/generate-model-manifest.ts",
    );
    process.exit(1);
  }
  console.log("pinned.rs matches the pinned Hugging Face commits");
} else {
  writeFileSync(output, generated);
  console.log(`wrote ${path.relative(root, output)}`);
}
