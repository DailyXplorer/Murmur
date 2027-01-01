import {
  startTransition,
  useEffect,
  useRef,
  useState,
  type RefObject,
} from "react";

/** How far outside the visible part of the page an element counts as near:
 * more than a screen, so a quick scroll finds what it holds already drawn. */
const MARGIN = "1000px 0px";

type Listener = (near: boolean) => void;

/** One observer for all the elements of a scroll area, as a long list would
 * otherwise have one for each of its rows. */
class NearObserver {
  private readonly listeners = new Map<Element, Listener>();
  private readonly observer: IntersectionObserver;

  constructor(root: Element | null) {
    this.observer = new IntersectionObserver(
      (entries) => {
        // A transition: what comes near is drawn between two frames of the
        // scroll and never holds one back.
        startTransition(() => {
          for (const entry of entries) {
            this.listeners.get(entry.target)?.(entry.isIntersecting);
          }
        });
      },
      { root, rootMargin: MARGIN },
    );
  }

  observe(element: Element, listener: Listener): () => void {
    this.listeners.set(element, listener);
    this.observer.observe(element);
    return () => {
      this.listeners.delete(element);
      this.observer.unobserve(element);
    };
  }
}

const observers = new WeakMap<Element, NearObserver>();

const observerFor = (element: Element): NearObserver => {
  const area = element.closest("[data-settings-scroll]");
  const key = area ?? document.documentElement;
  const existing = observers.get(key);
  if (existing) return existing;
  const created = new NearObserver(area);
  observers.set(key, created);
  return created;
};

/**
 * Whether to draw what an element holds: `always`, or while it is in or near
 * the visible part of its page. `mayLeave` can keep it when it moves away, for
 * a row that holds the focus or something the user started.
 */
export const useNearViewport = (
  ref: RefObject<Element | null>,
  always: boolean,
  mayLeave: () => boolean,
): boolean => {
  const [near, setNear] = useState(always);
  // Still near when `always` ends: only the observer can say otherwise.
  if (always && !near) setNear(true);
  const shown = useRef(near);
  useEffect(() => {
    if (always) {
      shown.current = true;
      return;
    }
    const element = ref.current;
    if (!element) return;
    return observerFor(element).observe(element, (isNear) => {
      if (isNear === shown.current || !(isNear || mayLeave())) return;
      shown.current = isNear;
      setNear(isNear);
    });
  }, [ref, always, mayLeave]);
  return near || always;
};
