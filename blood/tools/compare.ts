/**
 * Runs two builds over the same corpora and compares what they return, byte
 * for byte: the app's code before and after a change, or the app's code and the
 * port.
 *
 *   bun compare.ts [--system-math <blood>] <reference> <other> [size] [operation…]
 */
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { cpus, tmpdir } from "node:os";
import { basename, join } from "node:path";
import { comparisonCorpora, corpus, recordsOf } from "./corpus";
import { rustLiterals } from "./texts";

const args = process.argv.slice(2);
const mathAt = args.indexOf("--system-math");
const systemMath = mathAt < 0 ? undefined : args.splice(mathAt, 2)[1];
const [reference, other, size = "1", ...only] = args;
if (!other) {
  console.error(
    "usage: bun compare.ts [--system-math <blood>] <reference> <other> [size] [operation…]",
  );
  process.exit(2);
}

const folder = mkdtempSync(join(tmpdir(), "murmur-compare-"));
const literals = rustLiterals(join(import.meta.dir, "../../src-tauri"));
const operations = Object.entries(comparisonCorpora(literals, Number(size)));
const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
let failed = false;

async function run(binary: string, op: string, input: string, output: string) {
  const child = Bun.spawn([binary, "run", op, input, output], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  if ((await child.exited) !== 0) {
    throw new Error(
      `${binary} run ${op}: ${await new Response(child.stderr).text()}`,
    );
  }
  const bytes = readFileSync(output);
  rmSync(output);
  return recordsOf(bytes);
}

const show = (record: Uint8Array) =>
  JSON.stringify(decoder.decode(record.subarray(0, 400)));

const number = (record: Uint8Array, at: number) =>
  new DataView(record.buffer, record.byteOffset).getInt32(at, true);

const same = (left: Uint8Array, right: Uint8Array) =>
  Buffer.compare(left, right) === 0;

// Rust 1.96 knows Unicode 17, as Bun does; Blood 0.0.28 knows Unicode 18. So a
// difference is right only about a character Bun does not know, or one whose
// uppercase, the second of the three texts, is such a character.
function isNewCharacter(input: Uint8Array, answer: Uint8Array): boolean {
  const upper = decoder.decode(answer).split("|")[1] ?? "";
  return /\p{Cn}/u.test(String.fromCodePoint(number(input, 0)) + upper);
}

/**
 * The operations that measure sound. `log10`, `pow` and `tanh` are Blood's own
 * on every system, and in Rust the system's, which differ between macOS,
 * Windows and Linux too. A difference is right only where the same port, built
 * with the system's three functions and given as `--system-math`, answers what
 * Rust does to the last bit.
 */
const SOUND = [
  "levels",
  "is_silent",
  "speech_frames",
  "gain",
  "split",
  "speech_pieces",
  "release_tail",
];

async function compare(op: string, records: Generator<string | Uint8Array>) {
  const input = join(folder, op);
  const bytes = corpus(records);
  writeFileSync(input, bytes);
  const inputs = recordsOf(bytes);
  try {
    const math = SOUND.includes(op) ? systemMath : undefined;
    const answers = await Promise.all([
      run(reference, op, input, `${input}.reference`),
      run(other, op, input, `${input}.other`),
      math ? run(math, op, input, `${input}.system-math`) : undefined,
    ]);
    const [expected, actual, exact] = answers;
    if (
      answers.some((records) => records && records.length !== inputs.length)
    ) {
      throw new Error(
        `${inputs.length} records gave ${answers.map((records) => records?.length)}`,
      );
    }
    let excused = 0;
    const wrong: number[] = [];
    inputs.forEach((record, at) => {
      if (exact && !same(expected[at], exact[at])) wrong.push(at);
      else if (same(expected[at], actual[at])) return;
      else if (exact || (op === "chars" && isNewCharacter(record, actual[at])))
        excused++;
      else wrong.push(at);
    });
    if (wrong.length > 0) failed = true;
    console.log(
      `${wrong.length ? "DIFFERENT" : "same     "} ${op.padEnd(15)} ${inputs.length} records, ` +
        `${(bytes.length / 1e6).toFixed(1)} MB` +
        (wrong.length ? `, ${wrong.length} differ` : "") +
        (excused
          ? `, ${excused} excused: ${math ? "log10" : "Unicode 18"}`
          : ""),
    );
    for (const at of wrong.slice(0, 3)) {
      console.log(
        `  #${at} ${show(inputs[at])}\n    ${basename(reference)}: ${show(expected[at])}\n    ${basename(other)}: ${show(actual[at])}`,
      );
    }
  } catch (error) {
    failed = true;
    console.log(`FAILED    ${op}: ${error}`);
  }
  rmSync(input);
}

const queue = operations.filter(
  ([op]) => only.length === 0 || only.includes(op),
);
await Promise.all(
  Array.from(
    { length: Math.max(1, Math.floor(cpus().length / 2)) },
    async () => {
      for (let next = queue.shift(); next; next = queue.shift())
        await compare(next[0], next[1]());
    },
  ),
);
rmSync(folder, { recursive: true });
process.exit(failed ? 1 : 0);
