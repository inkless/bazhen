import { useEffect, useState } from "react";

/**
 * The time, moved on every `pace` ms, or as often as `pace` makes of the time it stands at;
 * `fixed` pins it, for a test or a story.
 */
export function useClock(pace: number | ((now: number) => number), fixed?: number): number {
  const [now, setNow] = useState(() => Date.now());
  const everyMs = typeof pace === "number" ? pace : pace(fixed ?? now);
  useEffect(() => {
    if (fixed !== undefined) return undefined;
    const timer = setInterval(() => setNow(Date.now()), everyMs);
    return () => clearInterval(timer);
  }, [everyMs, fixed]);
  return fixed ?? now;
}

/**
 * What a subject gives, or, while a larger view of it loads after "Show more", what the smaller one
 * showed: asking for more rows doesn't blank the screen.
 */
export function useShown<T>(live: { readonly status: string; readonly data?: T }): T | undefined {
  const [last, setLast] = useState<{ data: T } | undefined>(undefined);
  if (live.status === "loading") return last?.data;
  if (live.data !== undefined && live.data !== last?.data) setLast({ data: live.data });
  return live.data;
}
