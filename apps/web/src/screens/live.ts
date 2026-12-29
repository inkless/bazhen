import { useEffect, useState } from "react";
import { useConnection } from "../subjects/connection.ts";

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

/**
 * Whether what is read apart is to be drawn: all of it together once `isRead`, as a part that came in
 * by itself would push down what the person is about to press. It is drawn with what there is after
 * `mostMs`, and at once while the daemon can't be reached; once drawn it stays, whatever is read again.
 */
export function useTogether(isRead: boolean, mostMs: number): boolean {
  const { link } = useConnection();
  const [isDrawn, setDrawn] = useState(false);
  useEffect(() => {
    const due = setTimeout(() => setDrawn(true), mostMs);
    return () => clearTimeout(due);
  }, [mostMs]);
  const canBeRead = link === "connecting" || link === "up";
  if (!isDrawn && (isRead || !canBeRead)) setDrawn(true);
  return isDrawn;
}
