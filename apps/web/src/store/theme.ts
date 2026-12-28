import { type Colours, ThemeResponse, type TuiTheme } from "@bazhen/protocol/web";
import type { Theme, ThemeStore } from "@bazhen/web-ui/theme.ts";
import type { Client } from "../client/client.ts";

/** The theme as the daemon has it: the choice, the look terminals have under it, and the colours. */
export interface Themed {
  readonly theme: Theme;
  readonly look: TuiTheme;
  readonly colours: Colours;
}

/**
 * What came of the last choice made here: how many terminals kept their old colors, and how many of
 * those never take new ones, their holder being older; or why it failed.
 */
export type ThemeOutcome =
  | { readonly kept: number; readonly older: number }
  | { readonly error: unknown };

/**
 * The one theme choice, light or dark and in whose colours, which the daemon keeps for every
 * device. A choice made here shows at once, and goes back to the daemon's if it fails.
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

/** One thing the person picks: how the page has it, and how the daemon is asked for it. */
interface Pick<T> {
  readonly shown: () => T;
  readonly show: (value: T) => void;
  readonly ask: (value: T) => Promise<ThemeOutcome>;
  /** What came of the last one picked, once no other waits. */
  readonly settled: (done: ThemeOutcome) => void;
}

/** A pick shown at once and asked for one at a time, so that the last one stands. */
function picking<T>({ shown, show, ask, settled }: Pick<T>) {
  let daemons: { readonly value: T } | null = null;
  let isAsking = false;
  /** The one picked since the one being asked for. */
  let next: { readonly value: T } | null = null;
  /** Whether the daemon told of itself since the last one was asked for. */
  let isToldSince = false;

  const follow = (value: T) => {
    if (value !== shown()) show(value);
  };
  const askOnce = (value: T) => {
    isToldSince = false;
    return ask(value);
  };
  const askAll = async (value: T, before: T) => {
    isAsking = true;
    let done = await askOnce(value);
    while (next !== null) {
      const { value: later } = next;
      next = null;
      done = await askOnce(later);
    }
    isAsking = false;
    if ("error" in done) follow(daemons === null ? before : daemons.value);
    else if (isToldSince && daemons !== null) follow(daemons.value);
    settled(done);
  };
  return {
    isAsking: () => isAsking,
    pick(value: T) {
      const before = shown();
      show(value);
      if (isAsking) next = { value };
      else void askAll(value, before);
    },
    told(value: T) {
      daemons = { value };
      isToldSince = true;
      if (!isAsking) follow(value);
    },
  };
}

/** The choice over `client`, drawn and remembered for the next first paint by `page`. */
export function createThemeChoice(
  client: Client,
  page: ThemeStore,
  log: (message: string, detail?: unknown) => void,
): ThemeChoice {
  /** The look the daemon has terminals in, once it told of it. */
  let look: TuiTheme | null = null;
  let outcome: ThemeOutcome | null = null;
  let isTelling = false;
  const wakes = new Set<() => void>();
  const wake = () => {
    for (const each of wakes) each();
  };
  page.subscribe(wake);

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
  const ask = async (path: string, body: object): Promise<ThemeOutcome> => {
    try {
      const done = await client.act(path, body, client.newKey(), ThemeResponse);
      return { kept: done.kept.length, older: done.older?.length ?? 0 };
    } catch (error) {
      return { error };
    }
  };
  const settled = (done: ThemeOutcome) => {
    outcome = done;
    wake();
  };
  const themes = picking<Theme>({
    shown: page.theme,
    show: page.choose,
    ask: (theme) => ask("/v1/theme", { theme }),
    settled(done) {
      settled(done);
      // The page chosen on is the one in use, and the daemon's look is still the last choice's.
      if (!("error" in done) && page.theme() === "system") void tellLook();
    },
  });
  const colours = picking<Colours>({
    shown: page.colours,
    show: page.chooseColours,
    ask: (chosen) => ask("/v1/theme/colours", { colours: chosen }),
    settled,
  });

  return {
    theme: page.theme,
    colours: page.colours,
    scheme: page.scheme,
    subscribe: (listener) => {
      wakes.add(listener);
      return () => {
        wakes.delete(listener);
      };
    },
    outcome: () => outcome,
    choose(theme) {
      outcome = null;
      themes.pick(theme);
    },
    chooseColours(chosen) {
      outcome = null;
      colours.pick(chosen);
    },
    told(now) {
      look = now.look;
      themes.told(now.theme);
      colours.told(now.colours);
    },
    used() {
      if (themes.isAsking() || look === null || page.theme() !== "system") return;
      if (look !== page.scheme()) void tellLook();
    },
  };
}
