import { followViewport } from "@bazhen/web-ui/viewport.ts";
import { useEffect } from "react";
import { inTerminal } from "../terminal/focus.ts";

/**
 * Sizes the page to the part of the window the user sees, as shell.css reads it, so a soft
 * keyboard shortens the page rather than covering its bottom.
 */
export function useAppViewport(): void {
  useEffect(() => {
    const root = document.documentElement;
    const focus = { events: document, inTerminal: () => inTerminal(document.activeElement) };
    const stop = followViewport(window, focus, (viewport) => {
      root.style.setProperty("--app-top", `${viewport.top}px`);
      root.style.setProperty("--app-height", `${viewport.height}px`);
      root.toggleAttribute("data-keyboard", viewport.keyboard);
      root.toggleAttribute("data-typing", viewport.typing);
    });
    return () => {
      stop();
      for (const property of ["--app-top", "--app-height"]) root.style.removeProperty(property);
      for (const flag of ["data-keyboard", "data-typing"]) root.removeAttribute(flag);
    };
  }, []);
}
