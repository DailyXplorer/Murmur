/*
 * The stylesheet an older WebKit loads in place of the main one.
 *
 * The main stylesheet is built for a WebKit with `light-dark()` (Safari 17.5),
 * the floor of the Astryx theme CSS; without it every theme colour is invalid.
 * Lowering the whole sheet for Safari 14 instead made it 1.6 MB, for every
 * user. So the build keeps the main sheet modern and writes this second copy,
 * which `src/lib/legacyWebKit.ts` swaps in only where that is missing:
 *
 * 1. `@scope` blocks (Safari 17.4) become ordinary rules (`flattenScopes`).
 *    The main sheet has none left either: they are slow in every WebKit
 *    (scripts/fast-webkit-css.ts).
 * 2. Lightning CSS lowers the rest for Safari 14, `light-dark()` included,
 *    as the main sheet was lowered before Astryx.
 */
import postcss, {
  type AtRule,
  type Container,
  type Node,
  type Root,
} from "postcss";
import { transform } from "lightningcss";

/** Where the build writes the legacy sheet, beside the main one. */
export const LEGACY_STYLESHEET = "legacy-webkit.css";

/** Safari 14, as Lightning CSS encodes a version (major << 16). */
const SAFARI_14 = { safari: 14 << 16 };

/** The text inside the first balanced parentheses of `params`, and the rest. */
function firstGroup(params: string): { inner: string; rest: string } | null {
  const start = params.indexOf("(");
  if (start < 0) return null;
  let depth = 0;
  for (let i = start; i < params.length; i += 1) {
    if (params[i] === "(") depth += 1;
    else if (params[i] === ")") {
      depth -= 1;
      if (depth === 0) {
        return {
          inner: params.slice(start + 1, i).trim(),
          rest: params.slice(i + 1),
        };
      }
    }
  }
  return null;
}

/**
 * The selector a scope root takes where `:scope` was written. `:scope` counts
 * as one pseudo-class; the roots Astryx writes are `:where(<attributes>)`, and
 * `:is(<attributes>)` keeps that weight. Any other root keeps its own.
 */
function rootSelector(root: string): string {
  const where = /^:where\(([\s\S]*)\)$/.exec(root);
  return where ? `:is(${where[1]})` : `:is(${root})`;
}

/**
 * Rewrites each rule of a scope body for the scope root `root`: a selector
 * with `:scope` gets the root in its place, any other one is matched among
 * the root's descendants, which is what a scoped selector without `:scope`
 * means. The root's own weight is not added, as in `@scope`.
 */
function rescope(body: Container, root: string): void {
  const scoped = rootSelector(root);
  const ancestor = /^:where\(/.test(root) ? root : `:where(${root})`;
  body.walkRules((rule) => {
    // A nested rule is relative to its parent, which already got the root,
    // and a keyframe's `from` or `50%` is not a selector.
    for (let up: Node | undefined = rule.parent; up && up !== body;) {
      if (up.type === "rule") {
        // Outside `@scope`, a `:scope` left here would mean `:root`.
        if (rule.selector.includes(":scope")) {
          throw new Error(
            `legacy WebKit CSS: a nested \`:scope\` cannot be flattened (${rule.selector})`,
          );
        }
        return;
      }
      if (up.type === "atrule" && /keyframes$/i.test((up as AtRule).name)) {
        return;
      }
      up = up.parent as Node | undefined;
    }
    rule.selectors = rule.selectors.map((selector) =>
      selector.includes(":scope")
        ? selector.replace(/:scope\b/g, scoped)
        : `${ancestor} ${selector}`,
    );
  });
}

/**
 * Replaces every `@scope (<root>) [to (<limit>)] { … }` with its rules,
 * rewritten for the root.
 *
 * The lower limit is dropped. Murmur nests no theme inside another: the only
 * scope roots are `<html>` and the root `Theme` of the same window, which
 * carry the same theme, so a limit could only stop a rule at an element that
 * re-declares the same values.
 */
export function flattenIn(root: Root): void {
  root.walkAtRules("scope", (scope: AtRule) => {
    const group = firstGroup(scope.params);
    // A scope with no root is scoped to the parent of the sheet's owner
    // node, which a flattened rule cannot name. Astryx writes none; fail the
    // build rather than drop its rules.
    if (group == null) {
      throw new Error(
        `legacy WebKit CSS: \`@scope\` without a root cannot be flattened (@scope ${scope.params})`,
      );
    }
    rescope(scope, group.inner);
    scope.replaceWith(scope.nodes ?? []);
  });
}

/** `css` without its `@scope` blocks (see `flattenIn`). */
export function flattenScopes(css: string): string {
  const root: Root = postcss.parse(css);
  flattenIn(root);
  return root.toString();
}

/** The legacy copy of a built stylesheet (see the top of this file). */
export function toLegacyWebKitCss(css: string, filename: string): string {
  const flat = flattenScopes(css);
  const { code } = transform({
    filename,
    code: Buffer.from(flat),
    minify: true,
    targets: SAFARI_14,
  });
  return code.toString();
}
