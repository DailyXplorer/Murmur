import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import path from "node:path";
import postcss from "postcss";
import {
  astryxTheme,
  closeLastChild,
  dropUnusedAtoms,
} from "./fast-webkit-css";

const ROOT = path.join(import.meta.dir, "..");
const read = (file: string) => readFileSync(path.join(ROOT, file), "utf8");
const squash = (css: string) => css.replace(/\s+/g, " ").trim();

describe("astryxTheme", () => {
  const themed = (css: string) =>
    postcss([astryxTheme]).process(css, { from: undefined }).css;

  test("writes the theme family with no `@scope` and no `:has()` on the root", () => {
    const family = read("src/styles/astryx/murmur-family.css");
    expect(family).toContain("@scope");
    expect(family).toMatch(/html[^{};]*:has\(/);
    const out = themed(family);
    expect(out).not.toContain("@scope");
    expect(out).not.toMatch(/html[^{};]*:has\(/);
    // The half of the same rules that Murmur's pages do match.
    for (const scheme of ["light", "dark"]) {
      expect(out).toMatch(
        new RegExp(
          `html\\[data-theme="${scheme}"\\]:where\\(\\[data-astryx-theme="murmur"\\][^{]*\\{ color-scheme: ${scheme}; \\}`,
        ),
      );
    }
  });

  test("every page that loads the theme names one on <html>, which the dropped rules rely on", () => {
    for (const page of ["index.html", "src/history-picker/index.html"]) {
      expect(read(page)).toMatch(/<html[^>]* data-astryx-theme="murmur"/);
    }
  });

  test("leaves every other `:has()` alone", () => {
    const css =
      'html[data-theme="dark"]:has(.a) { color: red; } .a:has(.b), .c { color: blue; }';
    expect(themed(css)).toBe(css);
  });
});

describe("dropUnusedAtoms", () => {
  const scripts = [
    'const a={k:"x1k57tk5 x9f619"};',
    'document.body.className="on"',
  ];

  test("keeps the classes a script contains and drops the others", () => {
    const css = `.x1k57tk5 { color: red; } .xabcdef1 { color: blue; }
      .x9f619:hover, .xabcdef1:hover { color: green; }`;
    expect(squash(dropUnusedAtoms(css, scripts))).toBe(
      ".x1k57tk5 { color: red; } .x9f619:hover { color: green; }",
    );
  });

  test("keeps every name that is not a StyleX class", () => {
    const css =
      ".astryx-button { color: red; } .extra { color: red; } .x { color: red; } " +
      '.space-y-4 { color: red; } [data-size="lg"] { color: red; }';
    expect(dropUnusedAtoms(css, scripts)).toBe(css);
  });

  test("a class named in parentheses is not one the element must have", () => {
    const css =
      ".x9f619:not(.xabcdef1) { color: red; } .x9f619:is(.xabcdef1, .on) { color: red; }";
    expect(dropUnusedAtoms(css, scripts)).toBe(css);
  });

  test("a parent that no script names takes its rule with it", () => {
    expect(dropUnusedAtoms(".xabcdef1 > .on { color: red; }", scripts)).toBe(
      "",
    );
  });

  test("removes the conditions left empty, never a layer, which sets the order", () => {
    const css = `@layer astryx {
        @media (hover: hover) { .xabcdef1:hover { color: red; } }
      }
      @layer base { a { color: red; } }`;
    expect(squash(dropUnusedAtoms(css, scripts))).toBe(
      "@layer astryx { } @layer base { a { color: red; } }",
    );
  });
});

describe("closeLastChild", () => {
  test("asks for the parent before the last child, with the same weight", () => {
    expect(
      closeLastChild(
        ":where(.space-y-1\\.5>:not(:last-child)){margin:0}" +
          ":where(.sm\\:divide-y > :not(:last-child)){border:0}",
      ),
    ).toBe(
      ":where(:is(.space-y-1\\.5>*):is(:not(:last-child))){margin:0}" +
        ":where(:is(.sm\\:divide-y>*):is(:not(:last-child))){border:0}",
    );
  });

  test("leaves the other selectors alone", () => {
    const css =
      ".a>:not(:last-child){margin:0}:where(.a>:not(:first-child)){margin:0}:where(.a .b>:not(:last-child)){margin:0}";
    expect(closeLastChild(css)).toBe(css);
  });
});
