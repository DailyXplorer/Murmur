/**
 * Writes a copy of the port that takes `log10`, `pow` and `tanh` from the
 * system's C library, as Rust does, instead of Blood's own.
 *
 *   bun system-math.ts <new folder>
 *
 * The two libraries differ in the last place, which can move a frame that sits
 * on a threshold. `compare.ts` checks with this copy that nothing else does.
 */
import {
  cpSync,
  existsSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";

const out = process.argv[2];
if (!out || existsSync(out)) {
  console.error("usage: bun system-math.ts <new folder>");
  process.exit(2);
}
const root = join(import.meta.dir, "..");
for (const part of ["murmur", "driver", "workspace.blood"]) {
  cpSync(join(root, part), join(out, part), {
    recursive: true,
    filter: (path) => !path.endsWith("_tests.blood"),
  });
}

function edit(file: string, change: (text: string) => string) {
  const path = join(out, file);
  const before = readFileSync(path, "utf8");
  const after = change(before);
  if (after === before) throw new Error(`nothing to change in ${file}`);
  writeFileSync(path, after);
}

const SERVICE = "murmur.gain.Math";
edit("murmur/gain.blood", (text) => {
  const bound = text.replace(/std\.f32\.(log10|pow|tanh)\(/g, `${SERVICE}.$1(`);
  return `${bound}
pub extern service Math {
    fn log10(x: f32) -> f32 = "log10f"
    fn pow(x: f32, y: f32) -> f32 = "powf"
    fn tanh(x: f32) -> f32 = "tanhf"
}
`;
});
edit("murmur/package.blood", (text) =>
  text.replace(
    "caps: []",
    'caps: []\n    ffi: Ffi { symbols: ["log10f", "powf", "tanhf"], linux: Link { libs: ["m"] } }',
  ),
);
edit("driver/package.blood", (text) =>
  text.replace(
    'Dep { name: "murmur" }',
    'Dep { name: "murmur", allow_ffi: true }',
  ),
);
edit("driver/main.blood", (text) =>
  text.replace("SystemStdio }", `SystemStdio, ${SERVICE} }`),
);

// A call out of Blood shows in the type of every function above it: the
// compiler names those that lack it, one layer of callers at a time.
for (;;) {
  const check = Bun.spawnSync(["blood", "check", "."], { cwd: out });
  const report = `${check.stdout}${check.stderr}`;
  const lacking = new Map(
    [...report.matchAll(/service_wiring:.* \(([\w.]+)\) at (\S+?):/g)].map(
      ([, name, file]) => [name, file],
    ),
  );
  if (lacking.size === 0) {
    if (check.exitCode === 0) break;
    throw new Error(report);
  }
  for (const [name, file] of lacking) {
    edit(file, (text) => {
      const [, namespace] = text.match(/^namespace (\S+)/m)!;
      const local = name.slice(namespace.length + 1).replaceAll(".", "\\.");
      return text.replace(
        new RegExp(
          `(fn ${local}(?:<[^>]*>)?\\(.*?\\)(?: -> [^{\\n]*?)?)( fails \\{.*?\\})? \\{`,
          "s",
        ),
        (_, head, fails = "") => `${head} needs { ${SERVICE} }${fails} {`,
      );
    });
  }
}
