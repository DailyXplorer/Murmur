import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import path from "node:path";
import {
  flattenScopes,
  LEGACY_STYLESHEET,
  toLegacyWebKitCss,
} from "./legacy-webkit-css";

const ROOT = path.join(import.meta.dir, "..");
const squash = (css: string) => css.replace(/\s+/g, " ").trim();

describe("flattenScopes", () => {
  test("`:scope` takes the root with the weight of one attribute", () => {
    const css = `@scope (:where([t="pink"], [t="blue"])) to ([t]) {
      :scope { --accent: pink; }
    }`;
    expect(squash(flattenScopes(css))).toBe(
      ':is([t="pink"], [t="blue"]) { --accent: pink; }',
    );
  });

  test("a selector without `:scope` matches the root's descendants, adding no weight", () => {
    const css = `@scope (:where([t="pink"])) to ([t]) {
      :where(h1, h2) { color: red; }
      .a > .b, .c { color: blue; }
    }`;
    expect(squash(flattenScopes(css))).toBe(
      ':where([t="pink"]) :where(h1, h2) { color: red; } ' +
        ':where([t="pink"]) .a > .b, :where([t="pink"]) .c { color: blue; }',
    );
  });

  test("keeps the layers and conditions around and inside the scope", () => {
    const css = `@layer astryx-theme {
      @scope (:where([t="pink"])) {
        @media (prefers-color-scheme: dark) { :scope { color-scheme: dark; } }
      }
    }`;
    expect(squash(flattenScopes(css))).toBe(
      "@layer astryx-theme { @media (prefers-color-scheme: dark) { " +
        ':is([t="pink"]) { color-scheme: dark; } } }',
    );
  });

  test("leaves keyframes and nested rules alone", () => {
    const css = `@scope (.root) {
      @keyframes spin { from { rotate: 0deg; } to { rotate: 1turn; } }
      .a { color: red; & .b { color: blue; } }
    }`;
    const out = squash(flattenScopes(css));
    expect(out).toContain("@keyframes spin { from { rotate: 0deg; } to {");
    expect(out).toContain(":where(.root) .a { color: red; & .b {");
  });

  test("leaves CSS without `@scope` as it was", () => {
    const css = ".a { color: red; }\n@media print { .b { color: blue; } }";
    expect(flattenScopes(css)).toBe(css);
  });
});

describe("the legacy copy of the Astryx theme family", () => {
  const family = readFileSync(
    path.join(ROOT, "src/styles/astryx/murmur-family.css"),
    "utf8",
  );
  const legacy = toLegacyWebKitCss(family, "murmur-family.css");

  test("has no `@scope` and no `light-dark()` left", () => {
    expect(family).toContain("@scope");
    expect(family).toContain("light-dark(");
    expect(legacy).not.toContain("@scope");
    expect(legacy).not.toContain("light-dark(");
  });

  test("still gives each accent its own colour", () => {
    for (const name of [
      "murmur",
      "murmur-blue",
      "murmur-green",
      "murmur-orange",
      "murmur-red",
      "murmur-yellow",
    ]) {
      // Lightning CSS writes `:is([x])` as `[x]`, which weighs the same.
      const rule = new RegExp(
        `(^|[}\\s])\\[data-astryx-theme="?${name}"?\\]\\{[^}]*--color-accent:`,
      );
      expect(legacy).toMatch(rule);
    }
  });

  test("resolves light and dark through the colour scheme", () => {
    expect(legacy).toContain("--lightningcss-light");
    expect(legacy).toContain("--lightningcss-dark");
  });
});

test("the page looks for the file the build writes", () => {
  const page = readFileSync(path.join(ROOT, "src/lib/legacyWebKit.ts"), "utf8");
  expect(page).toContain(`const LEGACY_STYLESHEET = "${LEGACY_STYLESHEET}";`);
});

test("a form the flattening cannot keep fails instead of being dropped", () => {
  // A scope without a root, and a `:scope` inside a nested rule, would
  // otherwise lose their rules or match `:root` on an older WebKit.
  expect(() => flattenScopes("@scope { .x { color: red } }")).toThrow(
    /without a root/,
  );
  expect(() =>
    flattenScopes("@scope (.a) { .b { :scope > & { color: red } } }"),
  ).toThrow(/nested `:scope`/);
});
