import { deviceStorage } from "./storage.ts";
import { themeStore, type ThemeStore } from "@bazhen/web-ui/theme.ts";

let shared: ThemeStore | undefined;

/** The page's one store, made on first use, so a module import touches no browser API. */
export const pageTheme = (): ThemeStore =>
  (shared ??= themeStore({
    storage: deviceStorage,
    root: document.documentElement,
    matchMedia: (query) => matchMedia(query),
    events: window,
  }));
