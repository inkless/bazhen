import { type FocusEvent, useCallback, useEffect, useRef, useState } from "react";

/** Whether focus is in the page's search box, or in what stands under it only for that. */
const isInSearch = () => document.activeElement?.matches("[type=search], .opened-last *") === true;

/**
 * Whether the person is in the page's search box, with what tells it by the page's own events. A
 * press elsewhere counts once it is over, as what goes from above it would move it from under the
 * pointer.
 */
export function useInSearch() {
  const [isIn, setIsIn] = useState(false);
  const isPressed = useRef(false);
  const look = useCallback(() => setIsIn(isInSearch()), []);
  useEffect(() => {
    let after: ReturnType<typeof setTimeout> | undefined;
    const release = () => {
      // The click comes after this.
      after = setTimeout(() => {
        isPressed.current = false;
        look();
      });
    };
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
    return () => {
      clearTimeout(after);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
    };
  }, [look]);
  return {
    isIn,
    onPointerDownCapture: () => {
      isPressed.current = true;
    },
    onFocusCapture: () => {
      if (!isPressed.current) look();
    },
    onBlurCapture: ({ relatedTarget }: FocusEvent) => {
      // Focus that goes on is told of where it comes. A window that is left keeps it.
      if (relatedTarget === null && !isPressed.current) look();
    },
  };
}
