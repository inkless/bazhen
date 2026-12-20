import { parseJson, TuiTheme, type KeysProblem, type KeysResponse } from "@bazhen/protocol/web";
import { appKeys } from "../app-keys/actions.ts";
import { keptByBrowser, shadowedByApp } from "../app-keys/conflicts.ts";
import { DEFAULT_BINDINGS } from "../app-keys/table.ts";
import type { DeviceStorage } from "../storage.ts";
import { APPLE_KEY_MAP, DEFAULT_KEY_MAP, parseKeyMap, type KeyMap } from "./keymap.ts";

/**
 * Where a device keeps its own terminal settings. Only the key map has a layer under it that every
 * device shares, the daemon's keys.toml; the device's own map is read over that.
 */
export const SETTINGS_KEYS = {
  /** `{ "shift+enter": "\u001b\r", "meta+.": null, … }`, over keys.toml's; `null` unbinds. */
  keyMap: "bazhen.keyMap",
  /** `"true"` for Option to send Alt+letter (Esc-prefixed keys), as kitty's `macos_option_as_alt`. */
  optionIsMeta: "bazhen.optionIsMeta",
  /** A CSS family list, `"Iosevka Term", monospace`, drawn ahead of the bundled font. */
  fontFamily: "bazhen.fontFamily",
  /** `"dark"` or `"light"`: the terminal set new agents and shells start in, apart from the page's. */
  terminalTheme: "bazhen.terminalTheme",
} as const;

/**
 * The terminal set new terminals start in, as this device's setting names it: the only theme
 * start, respawn and relaunch take, so the page's scheme can't reach them.
 */
const StartTheme = TuiTheme.brand<"StartTheme">();
export type StartTheme = ReturnType<typeof StartTheme.parse>;

const DEFAULT_START_THEME = StartTheme.parse("dark");

const FONT_FAMILY_MAX = 200;

export interface TerminalSettings {
  readonly keyMap: KeyMap;
  /**
   * Option sends Esc-prefixed keys (Alt+letter). Off by default, so Option types the characters it
   * puts on keys, as non-US Mac layouts need.
   */
  readonly optionIsMeta: boolean;
  /** The device's own font family, or null for the bundled font alone. */
  readonly fontFamily: string | null;
  /** A stored setting that couldn't be applied, to tell the user about. */
  readonly problem: string | null;
}

/** The CSS generic families, which a family list names bare; every other name it quotes. */
const GENERIC_FAMILIES = new Set([
  "serif",
  "sans-serif",
  "monospace",
  "cursive",
  "fantasy",
  "system-ui",
  "ui-serif",
  "ui-sans-serif",
  "ui-monospace",
  "ui-rounded",
  "math",
  "emoji",
  "fangsong",
]);
/** One word of an unquoted family name: a CSS identifier, which doesn't start with a digit. */
const IDENT = /^-?[\p{L}_][\p{L}\p{N}_-]*$/u;
/** A quoted family name, with nothing in it that could end the string or the rule around it. */
const QUOTED = /^(?:"([^"'\\;{}<>\p{Cc}]*)"|'([^"'\\;{}<>\p{Cc}]*)')$/u;

/** `entry` of a family list as a family a CSS `font-family` takes, quoted unless generic. */
function familyName(entry: string): string | null {
  const quoted = QUOTED.exec(entry);
  if (quoted !== null) {
    const name = (quoted[1] ?? quoted[2] ?? "").trim();
    return name === "" ? null : `"${name}"`;
  }
  const words = entry.split(/\s+/u);
  if (!words.every((word) => IDENT.test(word))) return null;
  const name = words.join(" ");
  return GENERIC_FAMILIES.has(name.toLowerCase()) ? name.toLowerCase() : `"${name}"`;
}

/**
 * The stored family list, each name re-quoted, or why it isn't one. xterm.js puts the list in a
 * canvas's `font` and in a style sheet, where one broken name would drop the whole list, bundled
 * font and all, or turn the rules after it into a comment.
 */
function storedFontFamily(stored: string | null): {
  family: string | null;
  problem: string | null;
} {
  if (stored === null) return { family: null, problem: null };
  const list = stored.trim();
  const entries = list.split(",").map((entry) => entry.trim());
  const names = entries.map(familyName);
  const bad = entries.find((_, i) => names[i] === null);
  const why =
    list === ""
      ? "it is empty"
      : list.length > FONT_FAMILY_MAX
        ? `it is longer than ${FONT_FAMILY_MAX} characters`
        : list.includes("/*") || list.includes("*/")
          ? "it may not contain a comment"
          : bad === ""
            ? "it has an empty name between its commas"
            : bad === undefined
              ? null
              : `${bad} is not a family name; put a name in quotes, as "Iosevka Term"`;
  return why === null
    ? { family: names.join(", "), problem: null }
    : { family: null, problem: `Your terminal font was not applied: ${why}.` };
}

function storedTerminalTheme(stored: string | null): {
  theme: StartTheme;
  problem: string | null;
} {
  if (stored === null) return { theme: DEFAULT_START_THEME, problem: null };
  const parsed = StartTheme.safeParse(stored);
  return parsed.success
    ? { theme: parsed.data, problem: null }
    : {
        theme: DEFAULT_START_THEME,
        problem: `Your terminal theme was not applied: ${JSON.stringify(stored)} is not light or dark.`,
      };
}

/** The terminal set this device starts new agents and shells in, and respawns them in. */
export const newTerminalTheme = (storage: Pick<DeviceStorage, "read">): StartTheme =>
  storedTerminalTheme(storage.read(SETTINGS_KEYS.terminalTheme)).theme;

/**
 * This device's settings; `apple` for an Apple platform, which gets its defaults too. Keys are the
 * defaults, then the daemon's keys.toml (`daemon`, null when it hasn't been read), then this
 * device's own, chord by chord.
 */
export function loadSettings(
  storage: Pick<DeviceStorage, "read">,
  apple = false,
  daemon: KeysResponse | null = null,
): TerminalSettings {
  const defaults = apple ? APPLE_KEY_MAP : DEFAULT_KEY_MAP;
  const shared = daemon === null ? defaults : overDefaults(defaults, daemon.terminal);
  const optionIsMeta = storage.read(SETTINGS_KEYS.optionIsMeta) === "true";
  const font = storedFontFamily(storage.read(SETTINGS_KEYS.fontFamily));
  const keys = storedKeyMap(storage.read(SETTINGS_KEYS.keyMap), shared);
  const theme = storedTerminalTheme(storage.read(SETTINGS_KEYS.terminalTheme));
  const file = daemon === null ? null : fileProblem(daemon, apple);
  const problems = [file, keys.problem, font.problem, theme.problem].filter((p) => p !== null);
  return {
    keyMap: keys.map,
    optionIsMeta,
    fontFamily: font.family,
    problem: problems.length === 0 ? null : problems.join(" "),
  };
}

function storedKeyMap(
  stored: string | null,
  defaults: KeyMap,
): { map: KeyMap; problem: string | null } {
  if (stored === null) return { map: defaults, problem: null };
  const parsed = parseKeyMap(parseJson(stored), defaults);
  return parsed.ok
    ? { map: parsed.map, problem: null }
    : { map: defaults, problem: `Your key map was not applied: ${parsed.error}.` };
}

/** `defaults` with the daemon's chords over them, which it has made canonical; null unbinds. */
function overDefaults(defaults: KeyMap, terminal: KeysResponse["terminal"]): KeyMap {
  const map = new Map(defaults);
  for (const { chord, text } of terminal) {
    if (text === null) map.delete(chord);
    else map.set(chord, text);
  }
  return map;
}

const listed = (problems: readonly KeysProblem[]) =>
  problems.map((p) => `${p.key}: ${p.problem}`).join("; ");

/**
 * What of keys.toml was not applied, the daemon's word and this app's on its actions, then what
 * of it applied but won't always fire: app keys the browser keeps, and terminal keys the app's own
 * keys take first, always or at times. Null when all of it works.
 */
function fileProblem(daemon: KeysResponse, apple: boolean): string | null {
  const app = appKeys(daemon.app);
  const skipped = [...daemon.problems, ...app.problems];
  const idle = [
    ...keptByBrowser(app.keys, apple),
    ...shadowedByApp(daemon.terminal, DEFAULT_BINDINGS, apple),
  ];
  const said = [
    skipped.length === 0 ? null : `Some of keys.toml was not applied: ${listed(skipped)}.`,
    idle.length === 0 ? null : `Some of keys.toml won't always fire: ${listed(idle)}.`,
  ].filter((s) => s !== null);
  return said.length === 0 ? null : said.join(" ");
}
