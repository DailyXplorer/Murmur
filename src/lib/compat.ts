/*
 * Shims for the older WebKit an app built for macOS 10.15 can run on.
 *
 * This module installs them when it is evaluated, so it must be the first
 * import of each window's entry: Astryx and react-markdown call these APIs
 * while their modules load (`Object.hasOwn` at the top level of Astryx's
 * modules), before any code in the entry's body runs. A shim installed from
 * the body came too late and the settings page never rendered.
 *
 * Each shim is installed only when the API is missing, so a current WebKit
 * runs its own implementation. The Popover API (Safari 17) needs none:
 * without `showPopover` Astryx shows and hides its layers with `display`
 * itself, and a polyfill made its tooltips stay hidden.
 */

type Indexable = { length: number; [index: number]: unknown };

const define = (target: object, name: string, value: unknown): void => {
  Object.defineProperty(target, name, {
    value,
    configurable: true,
    writable: true,
  });
};

// Safari 15.4.
if (typeof (Object as { hasOwn?: unknown }).hasOwn !== "function") {
  define(Object, "hasOwn", (target: object, key: PropertyKey): boolean =>
    Object.prototype.hasOwnProperty.call(target, key),
  );
}

// Safari 15.4. Same rules as the standard: the index is truncated and a
// negative one counts from the end.
function at(this: Indexable, index: number): unknown {
  const length = this.length;
  let i = Math.trunc(index) || 0;
  if (i < 0) i += length;
  return i < 0 || i >= length ? undefined : this[i];
}
for (const proto of [Array.prototype, String.prototype]) {
  if (typeof (proto as { at?: unknown }).at !== "function") {
    define(proto, "at", at);
  }
}

// Safari 15.4. Murmur only clones plain data (parsed Markdown, settings), so
// this covers what such data holds: objects, arrays, dates, maps, sets and
// regular expressions, with shared and circular references kept. Anything
// else (a function, a symbol, a class instance, a DOM node) throws
// `DataCloneError` as the native API does, rather than coming back as a
// silently truncated copy.
if (typeof globalThis.structuredClone !== "function") {
  const refuse = (value: unknown): never => {
    throw new DOMException(
      `${String(value)} could not be cloned.`,
      "DataCloneError",
    );
  };
  const clone = (value: unknown, seen: Map<unknown, unknown>): unknown => {
    if (typeof value === "function" || typeof value === "symbol") {
      return refuse(value);
    }
    if (value === null || typeof value !== "object") return value;
    if (seen.has(value)) return seen.get(value);
    if (value instanceof Date || value instanceof RegExp) {
      const copy =
        value instanceof Date
          ? new Date(value.getTime())
          : new RegExp(value.source, value.flags);
      seen.set(value, copy);
      return copy;
    }
    if (value instanceof Map) {
      const copy = new Map();
      seen.set(value, copy);
      value.forEach((v, k) => copy.set(clone(k, seen), clone(v, seen)));
      return copy;
    }
    if (value instanceof Set) {
      const copy = new Set();
      seen.set(value, copy);
      value.forEach((v) => copy.add(clone(v, seen)));
      return copy;
    }
    const proto = Object.getPrototypeOf(value);
    if (!Array.isArray(value) && proto !== Object.prototype && proto !== null) {
      return refuse(value);
    }
    // Trailing holes have no enumerable keys to restore the array length.
    const copy = Array.isArray(value) ? new Array(value.length) : {};
    seen.set(value, copy);
    for (const key of Object.keys(value)) {
      // A JSON key such as "__proto__" is data. Assignment would call the
      // inherited setter and change the prototype of the copy.
      Object.defineProperty(copy, key, {
        value: clone((value as Record<string, unknown>)[key], seen),
        enumerable: true,
        configurable: true,
        writable: true,
      });
    }
    return copy;
  };
  define(globalThis, "structuredClone", (value: unknown) =>
    clone(value, new Map()),
  );
}

// Safari 17.4. Astryx asks it whether a focus target can be seen: an element
// with no box (display: none on it or an ancestor) cannot, nor one its own
// style hides when the caller asks for that check.
if (typeof Element.prototype.checkVisibility !== "function") {
  define(
    Element.prototype,
    "checkVisibility",
    function (
      this: Element,
      options: {
        checkOpacity?: boolean;
        checkVisibilityCSS?: boolean;
        opacityProperty?: boolean;
        visibilityProperty?: boolean;
      } = {},
    ): boolean {
      if (!this.isConnected || this.getClientRects().length === 0) {
        return false;
      }
      const style = getComputedStyle(this);
      if (
        (options.checkVisibilityCSS || options.visibilityProperty) &&
        style.visibility !== "visible"
      ) {
        return false;
      }
      if (options.checkOpacity || options.opacityProperty) {
        for (let el: Element | null = this; el; el = el.parentElement) {
          if (getComputedStyle(el).opacity === "0") return false;
        }
      }
      return true;
    },
  );
}
