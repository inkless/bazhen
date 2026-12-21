import { useEffect } from "react";

/**
 * While a modal is open, a press where nothing can take focus leaves focus in it: on the overlay
 * beside it, or on the bare page, where a press lands in the frame before the overlay is hit, and
 * where one on the page under it, which can't be hit, falls through to. Else focus falls to the
 * page a moment, and an Escape then goes nowhere. It is the mousedown whose default moves focus, a
 * tap's included, so that is the one stopped; pointer and touch events, which scroll and which
 * dismiss, are left alone. What React Aria leaves usable above the modal, such as a popover opened
 * from it or the toasts, is none of these, so a press there focuses as it should.
 */
export function useKeepFocus(): void {
  useEffect(() => {
    const keep = (event: MouseEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      const dead =
        target === document.body ||
        target === document.documentElement ||
        target.classList.contains("modal-overlay");
      if (dead) event.preventDefault();
    };
    document.addEventListener("mousedown", keep, { capture: true });
    return () => {
      document.removeEventListener("mousedown", keep, { capture: true });
    };
  }, []);
}
