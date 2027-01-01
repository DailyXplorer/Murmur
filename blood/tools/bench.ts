/**
 * Times the same work in several builds, one after the other within each pass
 * so that a slow moment of the machine falls on all of them, on one core.
 *
 *   bun bench.ts [--passes n] [--only operation] name=binary…
 *
 * Prints Markdown: the median time of one record, how far the first and last
 * tenth of the rounds are from it, and what one record allocates.
 */
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { cpus, tmpdir } from "node:os";
import { join } from "node:path";
import { benchLoads, corpus, recordsOf } from "./corpus";

const args = process.argv.slice(2);
const option = (name: string) => {
  const at = args.indexOf(name);
  return at < 0 ? undefined : args.splice(at, 2)[1];
};
const passes = Number(option("--passes") ?? 5);
const only = option("--only");
const builds = args.map((arg) => arg.split("=") as [string, string]);
if (builds.length === 0 || builds.some(([, binary]) => !binary)) {
  console.error(
    "usage: bun bench.ts [--passes n] [--only operation] name=binary…",
  );
  process.exit(2);
}

/** Long enough for the clock, short enough to alternate often. */
const SLICE_NS = 60e6;
const WARM_UP_ROUNDS = 2;
const core = String(cpus().length - 1);
const pinned = Bun.which("taskset") ? ["taskset", "-c", core] : [];

interface Measure {
  times: number[];
  allocations?: number;
}

function bench(
  binary: string,
  op: string,
  input: string,
  rounds: number,
): Measure {
  const child = Bun.spawnSync([
    ...pinned,
    binary,
    "bench",
    op,
    input,
    String(rounds),
  ]);
  if (child.exitCode !== 0) throw new Error(`${binary} ${op}: ${child.stderr}`);
  const lines = child.stdout.toString().trim().split("\n");
  const allocs = lines[0].startsWith("allocs ") ? lines.shift() : undefined;
  return {
    times: lines.map(Number).slice(WARM_UP_ROUNDS),
    allocations: allocs && Number(allocs.split(" ")[1]),
  };
}

const at = (sorted: number[], share: number) =>
  sorted[Math.floor((sorted.length - 1) * share)];

function duration(ns: number): string {
  if (ns < 1e4) return `${ns.toFixed(0)} ns`;
  if (ns < 1e7) return `${(ns / 1e3).toFixed(1)} µs`;
  return `${(ns / 1e6).toFixed(2)} ms`;
}

const folder = mkdtempSync(join(tmpdir(), "murmur-bench-"));
const rows: string[][] = [];
for (const load of benchLoads()) {
  if (only && load.op !== only) continue;
  const input = join(folder, "corpus");
  const bytes = corpus(load.records());
  const records = recordsOf(bytes).length;
  writeFileSync(input, bytes);
  const measures = new Map<string, Measure>();
  const rounds = new Map<string, number>();
  for (const [name, binary] of builds) {
    const trial = bench(binary, load.op, input, WARM_UP_ROUNDS + 3).times;
    rounds.set(
      name,
      WARM_UP_ROUNDS +
        Math.max(
          5,
          Math.ceil(
            SLICE_NS /
              at(
                trial.sort((a, b) => a - b),
                0.5,
              ),
          ),
        ),
    );
  }
  for (let pass = 0; pass < passes; pass++) {
    for (const [name, binary] of builds) {
      const { times, allocations } = bench(
        binary,
        load.op,
        input,
        rounds.get(name)!,
      );
      const measure = measures.get(name) ?? { times: [] };
      measure.times.push(...times);
      measure.allocations = allocations;
      measures.set(name, measure);
    }
  }
  const cells = builds.map(([name]) => {
    const { times, allocations } = measures.get(name)!;
    const sorted = times.map((time) => time / records).sort((a, b) => a - b);
    const middle = at(sorted, 0.5);
    const spread = ((at(sorted, 0.9) - at(sorted, 0.1)) / 2 / middle) * 100;
    const allocated =
      allocations === undefined
        ? ""
        : `, ${Math.round(allocations / records)} allocs`;
    return {
      middle,
      text: `${duration(middle)} ±${spread.toFixed(0)} %${allocated}`,
    };
  });
  rows.push([
    `\`${load.op}\``,
    load.about,
    ...cells.map(({ middle, text }, index) =>
      index === 0
        ? text
        : `${text} (×${(middle / cells[0].middle).toFixed(2)})`,
    ),
  ]);
}
rmSync(folder, { recursive: true });

const header = ["Operation", "One record", ...builds.map(([name]) => name)];
console.log(
  `Core ${core} of ${cpus()[0].model}, ${passes} passes. ×n: n times the time of ${builds[0][0]}.\n`,
);
for (const row of [header, header.map(() => "---"), ...rows])
  console.log(`| ${row.join(" | ")} |`);
