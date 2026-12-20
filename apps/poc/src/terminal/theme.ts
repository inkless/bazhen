import type { ITheme } from "@xterm/xterm";
import type { Agent, TuiTheme } from "@bazhen/protocol/web";
import { terminalColours, type Resolved } from "@bazhen/web-ui/token-values.ts";

const ANSI_TOKEN = "color-terminal-ansi-";
/** `bright-red` as xterm.js names it, `brightRed`. */
const camelCase = (name: string) => name.replace(/-(\w)/g, (_, c: string) => c.toUpperCase());

/**
 * The agents whose terminal is in another set than `theme`, the one new terminals start in, and can
 * be respawned in it: a TUI picks its colours once, as it starts, so only a respawn brings it
 * another set.
 */
export const inOtherTheme = <
  A extends Pick<Agent, "state" | "theme"> & { readonly themes: readonly TuiTheme[] },
>(
  agents: readonly A[],
  theme: TuiTheme,
): A[] =>
  agents.filter(
    (a) =>
      (a.state === "running" || a.state === "exited") &&
      a.theme !== theme &&
      a.themes.includes(theme),
  );

/**
 * xterm.js's colours for one terminal set, by its name, from the same resolved tokens the contrast
 * test reads, so what it passes is what the terminal draws. The page's scheme has no part in it.
 */
export function terminalTheme(set: TuiTheme): ITheme {
  const colours: ReadonlyMap<string, Resolved> = terminalColours(set);
  const colour = (name: string) => {
    const resolved = colours.get(`color-terminal-${name}`);
    if (resolved === undefined) throw new Error(`the terminal set has no color-terminal-${name}`);
    return resolved.hex;
  };
  const ansi = Object.fromEntries(
    [...colours]
      .filter(([token]) => token.startsWith(ANSI_TOKEN))
      .map(([token, resolved]) => [camelCase(token.slice(ANSI_TOKEN.length)), resolved.hex]),
  );
  return {
    ...ansi,
    background: colour("bg"),
    foreground: colour("text"),
    cursor: colour("cursor"),
    cursorAccent: colour("bg"),
    selectionBackground: colour("selection"),
    selectionInactiveBackground: colour("selection"),
    selectionForeground: colour("selection-text"),
  };
}
