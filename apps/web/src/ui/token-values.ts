import type { Oklch, Scheme } from "./token-sheet.ts";
import generated from "./tokens.generated.json" with { type: "json" };

/** A resolved colour as `make tokens` writes it, with its sRGB fallback. */
export type Resolved = Oklch & { readonly hex: string };

type Table = Readonly<Record<string, Readonly<Record<string, Resolved>>>>;
const theme: Table = generated.theme;
const terminal: Table = generated.terminal;

function table(from: Table, context: string): ReadonlyMap<string, Resolved> {
  const colours = from[context];
  if (colours === undefined) throw new Error(`the generated tokens have no ${context}`);
  return new Map(Object.entries(colours));
}

/** The app's colours, by token name (`color-text`), under one scheme and contrast. */
export const themeColours = (scheme: Scheme, moreContrast: boolean) =>
  table(theme, moreContrast ? `${scheme}-more-contrast` : scheme);

/** One terminal set's colours, by token name (`color-terminal-bg`). */
export const terminalColours = (set: Scheme) => table(terminal, set);
