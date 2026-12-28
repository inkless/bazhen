import { useEffect, useRef, useState } from "react";

/**
 * How long a page that is shown again says nothing of a connection it lost: one that died while
 * the page was away is found out and replaced within a moment, which words would only flash over.
 */
export const QUIET_FOR_MS = 2_000;

/**
 * Whether to say nothing yet of a connection that `isAway`, as the page was only just shown again.
 * What was said before the page was hidden stays said.
 */
export function useQuietReturn(isAway: boolean): boolean {
  const [isQuiet, setQuiet] = useState(false);
  const away = useRef(isAway);
  useEffect(() => {
    away.current = isAway;
  }, [isAway]);
  useEffect(() => {
    let due: ReturnType<typeof setTimeout> | undefined;
    const turned = () => {
      clearTimeout(due);
      if (!away.current) setQuiet(true);
      if (document.visibilityState === "visible") {
        due = setTimeout(() => setQuiet(false), QUIET_FOR_MS);
      }
    };
    document.addEventListener("visibilitychange", turned);
    return () => {
      clearTimeout(due);
      document.removeEventListener("visibilitychange", turned);
    };
  }, []);
  return isQuiet;
}
