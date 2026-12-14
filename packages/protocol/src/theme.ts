import { z } from "zod";

/**
 * Light or dark: the terminal set a TUI is started for, which every client draws it in. A
 * terminal keeps the one its TUI was started for, and is drawn in it.
 */
export const TuiTheme = z.enum(["light", "dark"]);
export type TuiTheme = z.infer<typeof TuiTheme>;

/** `#rrggbb` as an OSC 10/11 reply writes it, `rgb:rrrr/gggg/bbbb`. */
export const oscColour = (hex: string) =>
  `rgb:${[1, 3, 5].map((i) => hex.slice(i, i + 2).repeat(2)).join("/")}`;
