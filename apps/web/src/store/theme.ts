import { ThemeResponse, type TuiTheme } from "@bazhen/protocol/web";
import type { Theme, ThemeStore } from "@bazhen/web-ui/theme.ts";
import type { Client } from "../client/client.ts";

/** The theme as the daemon has it: the choice, and the look terminals have under it. */
export interface Themed {
  readonly theme: Theme;
  readonly look: TuiTheme;
}

/** What came of the last choice made here: how many terminals kept their old colors, or why it failed. */
export type ThemeOutcome = { readonly kept: number } | { readonly error: unknown };

/**
 * The one theme choice, which the daemon keeps for every device. A choice made here shows at once,
 * and goes back to the daemon's if it fails.
 */
export interface ThemeChoice extends ThemeStore {
  /** What came of the last choice made here; null while it is under way, or for none. */
  readonly outcome: () => ThemeOutcome | null;
  /** Follows what the daemon has now. */
  readonly told: (now: Themed) => void;
  /** Has terminals look as this page does, now that it is in use, where the choice is the system's. */
  readonly used: () => void;
}

/** How long a page whose look wasn't taken waits before its next use tells it again. */
const PAUSE_MS = 5000;

/** The choice over `client`, drawn and remembered for the next first paint by `page`. */
export function createThemeChoice(
  client: Client,
  page: ThemeStore,
  log: (message: string, detail?: unknown) => void,
): ThemeChoice {
  let daemons: Themed | null = null;
  let outcome: ThemeOutcome | null = null;
  let isAsking = false;
  let isTelling = false;
  /** The choice made since the one being asked for. */
  let next: Theme | null = null;
  /** Whether the daemon told of itself since the last choice was asked for. */
  let isToldSince = false;
  const wakes = new Set<() => void>();
  const wake = () => {
    for (const each of wakes) each();
  };
  page.subscribe(wake);

  const follow = (theme: Theme | undefined) => {
    if (theme !== undefined && theme !== page.theme()) page.choose(theme);
  };
  const tellLook = async () => {
    if (isTelling) return;
    isTelling = true;
    try {
      const body = { look: page.scheme() };
      await client.act("/v1/theme/look", body, client.newKey(), ThemeResponse);
    } catch (error) {
      log("terminals weren't told how this page looks; its next use tells them", error);
      await new Promise((done) => setTimeout(done, PAUSE_MS));
    } finally {
      isTelling = false;
    }
  };
  const ask = async (theme: Theme): Promise<ThemeOutcome> => {
    isToldSince = false;
    try {
      const done = await client.act("/v1/theme", { theme }, client.newKey(), ThemeResponse);
      return { kept: done.kept.length };
    } catch (error) {
      return { error };
    }
  };
  /** Asks for `theme`, and then for the last one chosen meanwhile, so that the last one stands. */
  const askAll = async (theme: Theme, before: Theme) => {
    isAsking = true;
    let asked = theme;
    let done = await ask(asked);
    while (next !== null) {
      asked = next;
      next = null;
      done = await ask(asked);
    }
    isAsking = false;
    outcome = done;
    if ("error" in done) follow(daemons?.theme ?? before);
    else if (isToldSince) follow(daemons?.theme);
    wake();
    // The page chosen on is the one in use, and the daemon's look is still the last choice's.
    if (!("error" in done) && page.theme() === "system") await tellLook();
  };

  return {
    theme: page.theme,
    scheme: page.scheme,
    subscribe: (listener) => {
      wakes.add(listener);
      return () => {
        wakes.delete(listener);
      };
    },
    outcome: () => outcome,
    choose(theme) {
      const before = page.theme();
      outcome = null;
      page.choose(theme);
      if (isAsking) next = theme;
      else void askAll(theme, before);
    },
    told(now) {
      daemons = now;
      isToldSince = true;
      if (!isAsking) follow(now.theme);
    },
    used() {
      if (isAsking || daemons === null || page.theme() !== "system") return;
      if (daemons.look !== page.scheme()) void tellLook();
    },
  };
}
