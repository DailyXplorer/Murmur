import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { ciSteps, clippyStep, ignoredAdvisories } from "./check.ts";

assert.deepEqual(
  ciSteps.map((step) => [step.command, ...step.args].join(" ")),
  [
    "bun audit --ignore GHSA-fc5q-39xc-vjpf",
    "bun run check:translations",
    "bun run check:platforms",
    "bun run test:platforms",
    "bun run check:file-size",
    "bun run test:file-size",
    "bun run check:playwright-paths",
    "bun run test:playwright-paths",
    "bun run check:doctests",
    "bun run test:doctests",
    "bun run test:updater-manifest",
    "bun run test:release-contract",
    "bun run test:changed-paths",
    "bun run test:versions",
    "bun run test:macos-expanded",
    "bun run test:legacy-css",
    "bun run check:versions",
    "bun run lint",
    "bun run format:check",
    "bun run build",
    "bun run check:types",
  ],
);

// An ignored advisory says why it cannot be fixed yet.
for (const { id, why } of ignoredAdvisories) {
  assert.match(id, /^GHSA(-[0-9a-z]{4}){3}$/);
  assert.ok(why.length > 40, `${id} needs its reason`);
}

const clippy = clippyStep();
assert.equal(clippy.command, "cargo");
assert.equal(clippy.cwd, "src-tauri");
assert.deepEqual(clippy.args, [
  "clippy",
  "--locked",
  "--all-targets",
  "--all-features",
  "--",
  "-D",
  "warnings",
]);

// A dependency advisory must be visible even when the native build fails.
type TestStep = {
  run?: string;
  "working-directory"?: string;
  if?: string;
  "continue-on-error"?: boolean;
};
const { jobs, on, concurrency } = Bun.YAML.parse(
  readFileSync(
    new URL("../.github/workflows/test.yml", import.meta.url),
    "utf8",
  ),
) as {
  on: {
    workflow_dispatch: {
      inputs: { meetings_soak: { type: string; default: boolean } };
    };
  };
  concurrency: { group: string };
  jobs: {
    audit?: TestStep & { needs?: unknown; steps: TestStep[] };
    "rust-tests": {
      concurrency: { group: string; queue: string };
      steps: TestStep[];
    };
  };
};
const audit = jobs.audit;
assert.ok(audit && !audit.needs && !audit.if && !audit["continue-on-error"]);
assert.ok(
  audit.steps.some(
    (step) =>
      step.run === "cargo audit" &&
      step["working-directory"] === "src-tauri" &&
      !step.if &&
      !step["continue-on-error"],
  ),
  "audit the application lockfile on every test run",
);

const mac = jobs["rust-tests"];
// Without --all-targets, nextest compiles the examples but misses the icon
// comparison and all of the generator's unit tests.
assert.ok(
  mac.steps.some(
    (step) =>
      step.run === "cargo nextest run --locked --profile ci --all-targets" &&
      !step.if &&
      !step["continue-on-error"],
  ),
);

// GitHub normally replaces the pending run when a third request arrives.
// Soaks must queue across branches without serializing normal PRs.
assert.match(concurrency.group, /inputs\.meetings_soak && github\.run_id/);
assert.match(
  mac.concurrency.group,
  /inputs\.meetings_soak && 'macos-meetings-soak' \|\| format\('[^']+\{0\}', github\.run_id\)/,
);
assert.equal(mac.concurrency.queue, "max");
const input = on.workflow_dispatch.inputs.meetings_soak;
assert.equal(input.type, "boolean");
assert.equal(input.default, false);
const soak = mac.steps.find((step) =>
  step.run?.includes("meetings::soak::meetings_soak"),
);
assert.equal(soak?.if, "inputs.meetings_soak");
assert.ok(!soak?.["continue-on-error"]);

console.log("check contract passed");
