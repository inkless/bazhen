import type { TuiTheme } from "@bazhen/protocol/web";
import type { Oklch, Scheme, TerminalToken, ThemeToken } from "./token-sheet.ts";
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

const isThemeToken = (entry: [string, Resolved]): entry is [ThemeToken, Resolved] =>
  Object.hasOwn(generated.theme.light, entry[0]);

/** The app's colours, by token name (`color-text`), under one scheme and contrast. */
export const themeColours = (
  scheme: Scheme,
  moreContrast: boolean,
): ReadonlyMap<ThemeToken, Resolved> =>
  new Map(
    [...table(theme, moreContrast ? `${scheme}-more-contrast` : scheme)].filter(isThemeToken),
  );

const isTerminalToken = (entry: [string, Resolved]): entry is [TerminalToken, Resolved] =>
  Object.hasOwn(generated.terminal.dark, entry[0]);

/** One terminal set's colours, by token name (`color-terminal-bg`). */
export const terminalColours = (set: TuiTheme): ReadonlyMap<TerminalToken, Resolved> =>
  new Map([...table(terminal, set)].filter(isTerminalToken));
