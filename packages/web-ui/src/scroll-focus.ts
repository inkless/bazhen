import { useEffect, useRef, useState } from "react";

/**
 * Props for an overlay's body, its one scroller. While its content overflows it takes focus, so a
 * keyboard can scroll it when nothing in it can be focused; while it fits, it is no tab stop.
 */
export function useScrollFocus() {
  const ref = useRef<HTMLDivElement>(null);
  const [overflows, setOverflows] = useState(false);
  // Each render: its content may have changed which elements there are to watch.
  useEffect(() => {
    const body = ref.current;
    if (body === null) return undefined;
    const observer = new ResizeObserver(() => {
      setOverflows(body.scrollHeight > body.clientHeight);
    });
    observer.observe(body);
    for (const child of body.children) observer.observe(child);
    return () => {
      observer.disconnect();
    };
  });
  return { ref, ...(overflows ? { tabIndex: 0 } : {}) };
}
