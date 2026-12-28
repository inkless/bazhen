import type { Colours, TuiTheme } from "@bazhen/protocol/web";
import type { Oklch, TerminalToken } from "./token-sheet.ts";
import generated from "./tokens.generated.terminal.json" with { type: "json" };

/** A resolved colour as `make tokens` writes it, with its sRGB fallback. */
export type Resolved = Oklch & { readonly hex: string };

/** Resolved colours by context, each by token name. */
export type Table = Readonly<Record<string, Readonly<Record<string, Resolved>>>>;
const terminal: Table = generated.terminal;

/** The context `context` is in `colours`: Bazhen's carry no name. */
export const contextIn = (colours: Colours, context: string) =>
  colours === "bazhen" ? context : `${colours}-${context}`;

export function table(from: Table, context: string): ReadonlyMap<string, Resolved> {
  const colours = from[context];
  if (colours === undefined) throw new Error(`the generated tokens have no ${context}`);
  return new Map(Object.entries(colours));
}

/** What each theme is called on a screen, in the order they are shown. */
export const COLOURS_NAMES: Readonly<Record<Colours, string>> = generated.names;

/** Whether `name` is a theme's, as one kept by an older page may not be. */
export const isColours = (name: string): name is Colours => Object.hasOwn(generated.names, name);

/** Every theme, in the order they are shown. */
export const COLOURS: readonly Colours[] = Object.keys(generated.names).filter(isColours);

const isTerminalToken = (entry: [string, Resolved]): entry is [TerminalToken, Resolved] =>
  Object.hasOwn(generated.terminal.dark, entry[0]);

/** One terminal set's colours, by token name (`color-terminal-bg`). */
export const terminalColours = (
  set: TuiTheme,
  colours: Colours = "bazhen",
): ReadonlyMap<TerminalToken, Resolved> =>
  new Map([...table(terminal, contextIn(colours, set))].filter(isTerminalToken));
