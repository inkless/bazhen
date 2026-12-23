import { THEMES, THEME_KEY, type ThemeHost, themeStore } from "@bazhen/web-ui/theme.ts";
import { createContext, use, useSyncExternalStore } from "react";
import type { KeyMap } from "../terminal/keymap.ts";
import {
  type DeviceSettings,
  SETTINGS_KEYS,
  type TerminalSettings,
  loadSettings,
} from "../terminal/settings.ts";

/** Each setting a device keeps for itself, and the key it is stored under. */
export const STORED_AS = { theme: THEME_KEY, ...SETTINGS_KEYS } as const;

export type SettingName = keyof typeof STORED_AS;

const NAMES: readonly SettingName[] = [
  "theme",
  "terminalTheme",
  "fontFamily",
  "keyMap",
  "optionIsMeta",
];

/** A setting as this device has it. */
export interface StoredSetting {
  /** The text stored, or null for none, which leaves the default. */
  readonly text: string | null;
  /** Why that text can't be used, so that the default stands in for it. */
  readonly why: string | null;
}

export interface DeviceState {
  /** What applies: the default for whatever isn't stored or can't be used. */
  readonly settings: DeviceSettings;
  readonly stored: Readonly<Record<SettingName, StoredSetting>>;
  /** Whether the browser kept every change made here; one it didn't lasts until the page goes. */
  readonly isKept: boolean;
}

/** This device's settings, for the page's life: read as it opens, and again on each change. */
export interface DeviceStore {
  readonly current: () => DeviceState;
  /** Stores `text`, or stores nothing and answers why it can't be used. */
  readonly save: (name: SettingName, text: string) => string | null;
  /** Forgets what is stored, which brings the default back. */
  readonly forget: (name: SettingName) => void;
  /** Calls `wake` on each change, here or in another tab, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** What the store needs of the page. */
export interface DevicePage extends ThemeHost {
  /** The keys a device's own are laid over. */
  readonly keyMap: KeyMap;
}

const oneOf = (values: readonly string[], text: string) =>
  values.includes(text) ? null : `not ${values.join(" or ")}`;

/** Why `text` can't be used for a setting, by the checks it is loaded with; null where it can. */
function whyNot(name: SettingName, text: string, keyMap: KeyMap): string | null {
  if (name === "theme") return oneOf(THEMES, text);
  if (name === "optionIsMeta") return oneOf(["true", "false"], text);
  const key = STORED_AS[name];
  const { problems } = loadSettings({ read: (asked) => (asked === key ? text : null) }, keyMap);
  return problems[0]?.slice(`${key}: `.length) ?? null;
}

/** `text` with the curly quotes a phone may type made straight. */
const straightened = (text: string) => text.replace(/[“”„]/gu, '"').replace(/[‘’‚]/gu, "'");

/**
 * `storage`, but for what it doesn't keep: with site data blocked a write is dropped in silence, so
 * each is read back, and one that isn't there is held here for the page's life.
 */
function heldOver(storage: ThemeHost["storage"], wrote: () => void) {
  const unkept = new Map<string, string | null>();
  return {
    read: (key: string) => (unkept.has(key) ? (unkept.get(key) ?? null) : storage.read(key)),
    write(key: string, value: string | null) {
      storage.write(key, value);
      if (storage.read(key) === value) unkept.delete(key);
      else unkept.set(key, value);
      wrote();
    },
    isKept: () => unkept.size === 0,
  };
}

/** What `win` gives the store, but for what a host does: its storage. */
export const windowPage = (win: Window): Omit<ThemeHost, "storage"> => ({
  root: win.document.documentElement,
  // The one query a theme store asks, as a literal the lint can read.
  matchMedia: () => win.matchMedia("(prefers-color-scheme: dark)"),
  events: win,
});

export function createDeviceStore({ storage, keyMap, ...page }: DevicePage): DeviceStore {
  const wakes = new Set<() => void>();
  const held = heldOver(storage, () => change());
  let last: { readonly texts: string; readonly terminal: TerminalSettings } | null = null;
  /** `terminal`, or the equal one before it: an open terminal starts its stream again for another. */
  const sameTerminal = (terminal: TerminalSettings): TerminalSettings => {
    const { keyMap: keys, optionIsMeta, fontFamily } = SETTINGS_KEYS;
    const texts = JSON.stringify([keys, optionIsMeta, fontFamily].map((key) => held.read(key)));
    if (last?.texts !== texts) last = { texts, terminal };
    return last.terminal;
  };
  const readAll = (): DeviceState => {
    const settings = loadSettings(held, keyMap);
    const setting = (name: SettingName): StoredSetting => {
      const text = held.read(STORED_AS[name]);
      return { text, why: text === null ? null : whyNot(name, text, keyMap) };
    };
    return {
      settings: { ...settings, terminal: sameTerminal(settings.terminal) },
      stored: {
        theme: setting("theme"),
        terminalTheme: setting("terminalTheme"),
        fontFamily: setting("fontFamily"),
        keyMap: setting("keyMap"),
        optionIsMeta: setting("optionIsMeta"),
      },
      isKept: held.isKept(),
    };
  };
  let state = readAll();
  const change = () => {
    state = readAll();
    for (const wake of wakes) wake();
  };
  const theme = themeStore({ ...page, storage: held });
  page.events.addEventListener("storage", ({ key }) => {
    // A null key is another tab clearing all of storage.
    if (key === null || NAMES.some((name) => STORED_AS[name] === key)) change();
  });
  const put = (name: SettingName, text: string | null) => {
    if (name === "theme") theme.choose(THEMES.find((one) => one === text) ?? "system");
    else held.write(STORED_AS[name], text);
  };
  return {
    current: () => state,
    save(name, text) {
      const why = whyNot(name, text, keyMap);
      if (why === null) {
        put(name, text);
        return null;
      }
      const straight = straightened(text);
      if (whyNot(name, straight, keyMap) !== null) return why;
      put(name, straight);
      return null;
    },
    forget: (name) => put(name, null),
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}

/** The page's store of its device's settings, or the one a test or a story made. */
export const DeviceContext = createContext<DeviceStore | null>(null);

export function useDevice(): DeviceStore {
  const store = use(DeviceContext);
  if (store === null) throw new Error("useDevice was used outside a DeviceContext");
  return store;
}

/** The settings of `store`, drawing again on each change. */
export const useDeviceState = (store: DeviceStore): DeviceState =>
  useSyncExternalStore(store.watch, store.current);
