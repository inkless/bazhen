import type { TuiTheme } from "@bazhen/protocol/web";
import { createContext, type ReactNode, use } from "react";
import { createPortal } from "react-dom";

/**
 * Where the frame draws a terminal's line, over the screen and its Details; null where the screen
 * draws its own.
 */
export const LineContext = createContext<HTMLElement | null>(null);

/** A terminal's line in the terminal's colours, across the screen and its Details in the frame. */
export function ScreenLine({ theme, children }: { theme: TuiTheme; children: ReactNode }) {
  const at = use(LineContext);
  const line = <div data-terminal={theme}>{children}</div>;
  return at === null ? line : createPortal(line, at);
}
