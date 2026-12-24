import { hasSideTabs, type SizeClass, sizeClass } from "@bazhen/web-ui/viewport.ts";
import { useSyncExternalStore } from "react";

export { SIZE_CLASS_FROM } from "@bazhen/web-ui/viewport.ts";

/** Calls `listener` whenever the window is resized, as when a phone turns. */
function subscribe(listener: () => void): () => void {
  window.addEventListener("resize", listener);
  return () => window.removeEventListener("resize", listener);
}

const current = (): SizeClass => sizeClass(window.innerWidth, window.innerHeight);

/**
 * The window's size class (docs/app-architecture.md §7), rendering again when it changes. The shell
 * alone reads it, and decides which regions show and how; a screen takes the space it is given.
 */
export const useSizeClass = (): SizeClass => useSyncExternalStore(subscribe, current);

/** Whether a compact window has its tabs at the side, as a phone on its side does. */
export const useSideTabs = (): boolean =>
  useSyncExternalStore(subscribe, () => hasSideTabs(window.innerWidth, window.innerHeight));
