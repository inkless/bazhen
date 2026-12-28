import type { Colours } from "@bazhen/protocol/web";
import { contextIn, table, type Resolved, type Table } from "./terminal-values.ts";
import type { Scheme, ThemeToken } from "./token-sheet.ts";
import generated from "./tokens.generated.json" with { type: "json" };

const theme: Table = generated.theme;

const isThemeToken = (entry: [string, Resolved]): entry is [ThemeToken, Resolved] =>
  Object.hasOwn(generated.theme.light, entry[0]);

/** The app's colours, by token name (`color-text`), under one scheme and contrast of a theme. */
export const themeColours = (
  scheme: Scheme,
  moreContrast: boolean,
  colours: Colours = "bazhen",
): ReadonlyMap<ThemeToken, Resolved> => {
  const context = contextIn(colours, moreContrast ? `${scheme}-more-contrast` : scheme);
  return new Map([...table(theme, context)].filter(isThemeToken));
};
