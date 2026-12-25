import { type FocusEvent, useLayoutEffect, useRef } from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";

/**
 * Keeps the keys working on a screen as what holds focus goes from it: focus moves to what
 * `insteadOf` gives for it, else to the scroll pane. Focus that has gone elsewhere is left there.
 */
export function useFocusKept(
  insteadOf?: (screen: HTMLElement, gone: Element) => HTMLElement | null | undefined,
) {
  const screen = useRef<HTMLElement>(null);
  const held = useRef<Element | null>(null);
  useLayoutEffect(() => {
    const gone = held.current;
    if (gone === null || gone.isConnected) return;
    held.current = null;
    if (screen.current === null || document.activeElement !== document.body) return;
    (insteadOf?.(screen.current, gone) ?? scrollPaneIn(screen.current))?.focus();
  });
  return {
    ref: screen,
    onFocus: (event: FocusEvent) => {
      held.current = event.target;
    },
    // The window losing focus leaves the element its own, to have back with the window's.
    onBlur: (event: FocusEvent) => {
      if (document.activeElement !== event.target) held.current = null;
    },
  };
}
