import { Unicode11Addon } from "@xterm/addon-unicode11";
import type { Terminal } from "@xterm/xterm";

/** Gives characters their Unicode 11 widths, where xterm.js's own are Unicode 6's. */
export function measureWidths(term: Pick<Terminal, "loadAddon" | "unicode">): void {
  term.loadAddon(new Unicode11Addon());
  term.unicode.activeVersion = "11";
}
