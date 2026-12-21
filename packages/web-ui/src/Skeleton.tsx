import { useEffect, useState } from "react";

/** How long a load may take before its skeleton shows: a quicker one only flickers. */
const SKELETON_DELAY_MS = 300;

export interface SkeletonProps {
  /** What is loading, read out in place of the bars: "Loading what needs you". */
  label: string;
  /** How many rows of bars stand in for the content. */
  rows?: number;
  /** How long it waits before it draws; a story draws it at once. */
  delay?: number;
}

/**
 * Bars where content will be, while it loads, drawn only once the load has taken `delay`. It
 * reads out what is loading; it is not `aria-busy`, which would keep a reader waiting on it.
 */
export function Skeleton({ label, rows = 3, delay = SKELETON_DELAY_MS }: SkeletonProps) {
  const [shown, setShown] = useState(delay <= 0);
  useEffect(() => {
    if (delay <= 0) return undefined;
    const due = setTimeout(() => setShown(true), delay);
    return () => clearTimeout(due);
  }, [delay]);
  if (!shown) return null;
  return (
    <div className="skeleton" role="status">
      <span className="visually-hidden">{label}</span>
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="skeleton-row" aria-hidden="true">
          <span className="skeleton-bar" data-width="short" />
          <span className="skeleton-bar" data-width="long" />
        </div>
      ))}
    </div>
  );
}
