import { startTransition, useEffect, useState } from "react";

/**
 * How many of `total` items of a long list to draw: `first` with the page,
 * more than the tallest window shows, then the others `step` at a time, so
 * that opening the list never holds the window. `whole` draws them all at
 * once, for a page that must reach one of them.
 */
export const useProgressiveCount = (
  total: number,
  { whole, first, step }: { whole: boolean; first: number; step: number },
): number => {
  const [drawn, setDrawn] = useState(first);
  const missing = drawn < total;
  useEffect(() => {
    // Whole once, whole for good: closing a search must not take turns away.
    if (whole) setDrawn(Infinity);
    else if (missing) startTransition(() => setDrawn(drawn + step));
  }, [whole, missing, drawn, step]);
  return whole ? total : Math.min(drawn, total);
};
