import { useEffect, useState } from "react";

/** How long something may take before the terminal says so: words for a quicker one only flicker. */
const SLOW_AFTER_MS = 300;

/** Whether what is going on has ever taken long enough to say so. */
export function useSlow(isGoingOn: boolean): boolean {
  const [isSlow, setSlow] = useState(false);
  useEffect(() => {
    if (!isGoingOn) return undefined;
    const due = setTimeout(() => setSlow(true), SLOW_AFTER_MS);
    return () => clearTimeout(due);
  }, [isGoingOn]);
  return isSlow;
}
