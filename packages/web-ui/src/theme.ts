import type { Colours } from "@bazhen/protocol/web";
import { useSyncExternalStore } from "react";
import { isColours } from "./terminal-values.ts";
import type { Scheme } from "./token-sheet.ts";

/** Where a theme store keeps the device's choice; writing `null` forgets it. */
export interface ThemeStorage {
  read(key: string): string | null;
  write(key: string, value: string | null): void;
}

export const THEMES = ["system", "light", "dark"] as const;
export type Theme = (typeof THEMES)[number];

/** Per device, as the terminal settings are; index.html's head reads the same key. */
export const THEME_KEY = "bazhen.theme";

/** Whose colours the device drew last, kept as the theme is. */
export const COLOURS_KEY = "bazhen.colours";

export const parseTheme = (stored: string | null): Theme =>
  THEMES.find((t) => t === stored) ?? "system";

/** The device's stored theme. */
export const loadTheme = (storage: Pick<ThemeStorage, "read">): Theme =>
  parseTheme(storage.read(THEME_KEY));

export function saveTheme(theme: Theme, storage: Pick<ThemeStorage, "write">) {
  storage.write(THEME_KEY, theme === "system" ? null : theme);
}

/**
 * "system" leaves the choice to `prefers-color-scheme`, through the token stylesheet's
 * `color-scheme`.
 */
export function applyTheme(
  theme: Theme,
  root: Pick<HTMLElement, "dataset"> = document.documentElement,
): void {
  if (theme === "system") delete root.dataset["theme"];
  else root.dataset["theme"] = theme;
}

export const parseColours = (stored: string | null): Colours =>
  stored !== null && isColours(stored) ? stored : "bazhen";

/** Bazhen's own are the stylesheet's first, which it draws where the page names none. */
export function applyColours(
  colours: Colours,
  root: Pick<HTMLElement, "dataset"> = document.documentElement,
): void {
  if (colours === "bazhen") delete root.dataset["colors"];
  else root.dataset["colors"] = colours;
}

/** What a theme store reads from the page; the browser's own in the app, fakes in tests. */
export interface ThemeHost {
  readonly storage: ThemeStorage;
  readonly root: Pick<HTMLElement, "dataset">;
  readonly matchMedia: (query: string) => {
    readonly matches: boolean;
    addEventListener(type: "change", listener: () => void): void;
  };
  /** Where another tab's change to storage is announced. */
  readonly events: {
    addEventListener(
      type: "storage",
      listener: (event: Pick<StorageEvent, "key" | "newValue">) => void,
    ): void;
  };
}

export interface ThemeStore {
  readonly theme: () => Theme;
  /** Stores, applies and announces a choice. */
  readonly choose: (theme: Theme) => void;
  /** Whose colours the page is drawn in, light or dark. */
  readonly colours: () => Colours;
  /** Stores, applies and announces a choice of colours, as `choose` does of light or dark. */
  readonly chooseColours: (colours: Colours) => void;
  /** Light or dark as shown: the choice, or the system's under "system". */
  readonly scheme: () => Scheme;
  /**
   * Calls `listener` whenever what is shown may have changed: a choice here or in another tab of
   * this device, or the system's scheme. Returns the unsubscribe.
   */
  readonly subscribe: (listener: () => void) => () => void;
}

const DARK = "(prefers-color-scheme: dark)";

export function themeStore(host: ThemeHost): ThemeStore {
  let theme = loadTheme(host.storage);
  let colours = parseColours(host.storage.read(COLOURS_KEY));
  const listeners = new Set<() => void>();
  const announce = () => {
    for (const listener of listeners) listener();
  };
  const dark = host.matchMedia(DARK);
  dark.addEventListener("change", announce);
  host.events.addEventListener("storage", (event) => {
    // A null key is another tab clearing all of storage.
    if (event.key !== null && event.key !== THEME_KEY && event.key !== COLOURS_KEY) return;
    if (event.key !== COLOURS_KEY) {
      theme = parseTheme(event.newValue);
      applyTheme(theme, host.root);
    }
    if (event.key !== THEME_KEY) {
      colours = parseColours(event.newValue);
      applyColours(colours, host.root);
    }
    announce();
  });
  return {
    theme: () => theme,
    choose: (next) => {
      saveTheme(next, host.storage);
      applyTheme(next, host.root);
      theme = next;
      announce();
    },
    colours: () => colours,
    chooseColours: (next) => {
      host.storage.write(COLOURS_KEY, next === "bazhen" ? null : next);
      applyColours(next, host.root);
      colours = next;
      announce();
    },
    scheme: () => (theme === "system" ? (dark.matches ? "dark" : "light") : theme),
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

/** A store's theme, and a setter that stores and applies it. */
export function useTheme(store: ThemeStore): [Theme, (theme: Theme) => void] {
  const theme = useSyncExternalStore(store.subscribe, store.theme);
  return [theme, store.choose];
}
