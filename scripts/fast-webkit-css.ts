/*
 * The stylesheets as WebKit reads them fast. Nothing here changes what a page
 * looks like: each step replaces rules with equivalent ones, or drops rules
 * that no element can match. Measured on the settings window, on a page of 30
 * dictations (1,968 elements): 240 to 400 ms of style before, 45 ms after.
 *
 * 1. `astryxTheme`, in dev and in the build, for the theme family:
 *    - ordinary rules instead of its 138 `@scope` blocks, whose roots WebKit
 *      looks for again for each element it styles;
 *    - no rule for a page without a theme on `<html>` (`dropThemelessPage`).
 * 2. `dropUnusedAtoms`, in the build: the Astryx rules nothing can match.
 * 3. `closeLastChild`, in the build, after the minifier, which would undo it:
 *    Tailwind's `space-*` and `divide-*` in a form that asks for the parent
 *    first.
 */
import postcss, {
  type AtRule,
  type Plugin,
  type Root,
  type Rule,
} from "postcss";
import { flattenIn } from "./legacy-webkit-css";

/** `html:where(:not([data-astryx-theme])):has(…)`, whatever else it asks. */
const THEMELESS_PAGE =
  /^html(\[[^\]]*\])*:where\(:not\(\[data-astryx-theme\]\)\):has\(/;

/**
 * Drops the selectors that give `<html>` the colour scheme of a theme further
 * down when it has none itself. Murmur's pages write the theme on `<html>`
 * (index.html, src/history-picker/index.html), so they never match, but a
 * `:has()` on the root makes WebKit go through the page for every element
 * added: adding a row to a list of 1,700 took 1 ms, and takes nothing now.
 */
function dropThemelessPage(root: Root): void {
  root.walkRules((rule) => {
    if (!rule.selector.includes(":has(")) return;
    const kept = rule.selectors.filter(
      (selector) => !THEMELESS_PAGE.test(selector),
    );
    if (kept.length === 0) rule.remove();
    else if (kept.length < rule.selectors.length) rule.selectors = kept;
  });
}

/** The Astryx theme family, for every stylesheet Vite handles. */
export const astryxTheme: Plugin = {
  postcssPlugin: "murmur-astryx-theme",
  OnceExit(root) {
    flattenIn(root);
    dropThemelessPage(root);
  },
};

/** A StyleX class: `x` and a hash in base 36. */
const ATOM = /^x[0-9a-z]{4,8}$/;

/** The selector without what its parentheses hold: a class named in `:not()`,
 * `:is()` or `:has()` is not one the element must have. */
function outsideParentheses(selector: string): string {
  let depth = 0;
  let outside = "";
  for (const char of selector) {
    if (char === "(") depth += 1;
    else if (char === ")") depth -= 1;
    else if (depth === 0) outside += char;
  }
  return outside;
}

/**
 * `css` without the rules for StyleX classes that no script contains.
 *
 * Astryx ships one sheet for its hundred or so components and Murmur draws
 * with a few of them. StyleX writes each declaration as a class of its own
 * (`x1k57tk5`), and the components carry those classes as whole strings. A
 * class that no script of the bundle contains is therefore on no element. The
 * names put together at run time (`astryx-button`, `data-*`) are not of that
 * form and always stay.
 */
export function dropUnusedAtoms(css: string, scripts: string[]): string {
  const words = new Set(
    scripts.flatMap((script) => script.match(/[A-Za-z0-9_-]+/g) ?? []),
  );
  const canMatch = (selector: string) =>
    Array.from(outsideParentheses(selector).matchAll(/\.([\w-]+)/g)).every(
      ([, name]) => !ATOM.test(name) || words.has(name),
    );
  const root = postcss.parse(css);
  root.walkRules((rule: Rule) => {
    const kept = rule.selectors.filter(canMatch);
    if (kept.length === 0) rule.remove();
    else if (kept.length < rule.selectors.length) rule.selectors = kept;
  });
  // The conditions left with no rule. A layer stays, even empty: its first
  // mention sets its place in the order.
  const emptied = (): AtRule[] => {
    const found: AtRule[] = [];
    root.walkAtRules((rule) => {
      if (rule.name !== "layer" && rule.nodes?.length === 0) found.push(rule);
    });
    return found;
  };
  for (let rules = emptied(); rules.length > 0; rules = emptied()) {
    for (const rule of rules) rule.remove();
  }
  return root.toString();
}

/**
 * `css` with Tailwind's `:where(.divide-y>:not(:last-child))` written
 * `:where(:is(.divide-y>*):is(:not(:last-child)))`, which matches the same
 * elements with the same weight.
 *
 * As Tailwind writes it, WebKit asks "is it the last child?" of every element
 * of the page before it looks at the parent, and then has to style the last
 * element of any parent again, with all it holds, whenever something is added
 * after it. A menu or a toast added to `<body>` cost the whole page: 16 ms on
 * a short list, 68 ms on a long one, and nothing once the parent comes first.
 */
export function closeLastChild(css: string): string {
  return css.replace(
    /:where\(((?:\\.|[^\s>(),{}\\])+)\s*>\s*:not\(:last-child\)\)/g,
    ":where(:is($1>*):is(:not(:last-child)))",
  );
}
