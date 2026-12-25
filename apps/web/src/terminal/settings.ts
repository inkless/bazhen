import { TuiTheme, parseJson } from "@bazhen/protocol/web";
import { misplaced } from "./key-json.ts";
import { type KeyChanges, NO_CHANGES, brief, parseKeyChanges } from "./keymap.ts";

/** Where a device keeps its own terminal settings. */
export const SETTINGS_KEYS = {
  /** `{ "shift+enter": "\u001b\r", "meta+.": null, … }`, over config.toml's; `null` unbinds. */
  keyMap: "bazhen.keyMap",
  /** `"true"` for Option to send Alt+letter (Esc-prefixed keys), as kitty's `macos_option_as_alt`. */
  optionIsMeta: "bazhen.optionIsMeta",
  /** A CSS family list, `"Iosevka Term", Menlo`, drawn ahead of the bundled font. */
  fontFamily: "bazhen.fontFamily",
  /** The size of a terminal's text in px, a whole number. */
  fontSize: "bazhen.fontSize",
  /** `"dark"` or `"light"`: the terminal set new agents and shells start in, apart from the page's. */
  terminalTheme: "bazhen.terminalTheme",
} as const;

const FONT_FAMILY_MAX = 200;
/** The sizes a device can choose for its terminals' text, in px. */
export const FONT_SIZES = { smallest: 10, largest: 20 } as const;

/** How a device's terminals are drawn, and what Option types in them. */
export interface TerminalSettings {
  /**
   * Option sends Esc-prefixed keys (Alt+letter). Off by default, so Option types the characters it
   * puts on keys, as non-US Mac layouts need.
   */
  readonly optionIsMeta: boolean;
  /** The device's own font family, or null for the bundled font alone. */
  readonly fontFamily: string | null;
  /** The size of its text in px, or null for the default on this device. */
  readonly fontSize: number | null;
}

export const BUILT_IN: TerminalSettings = {
  optionIsMeta: false,
  fontFamily: null,
  fontSize: null,
};

/** What a device stored. */
export interface DeviceSettings {
  readonly keys: KeyChanges;
  readonly terminal: TerminalSettings;
  /** The terminal set to start programs in; null leaves it to the daemon. */
  readonly startTheme: TuiTheme | null;
  /** Each stored value that can't be used, by its key, and why. */
  readonly problems: readonly string[];
}

/** A stored value as it is used, or why it can't be. */
type Read<T> = { readonly value: T } | { readonly why: string };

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
function readFontFamily(stored: string): Read<string> {
  const list = stored.trim();
  if (list === "") return { why: "empty" };
  if (list.length > FONT_FAMILY_MAX) return { why: `longer than ${FONT_FAMILY_MAX} characters` };
  if (list.includes("/*") || list.includes("*/")) return { why: "contains a comment" };
  const names: string[] = [];
  for (const entry of list.split(",").map((part) => part.trim())) {
    if (entry === "") return { why: "an empty name between its commas" };
    const name = familyName(entry);
    if (name === null) {
      return {
        why: `${brief(entry)} is not a family name; put a name in quotes, as "Iosevka Term"`,
      };
    }
    names.push(name);
  }
  return { value: names.join(", ") };
}

function readFontSize(stored: string): Read<number> {
  const { smallest, largest } = FONT_SIZES;
  const size = /^\d+$/u.test(stored) ? Number(stored) : NaN;
  if (size >= smallest && size <= largest) return { value: size };
  return {
    why: `${JSON.stringify(brief(stored))} is not a whole number from ${smallest} to ${largest}`,
  };
}

function readKeys(stored: string): Read<KeyChanges> {
  const json = parseJson(stored);
  if (json === undefined) return { why: `not JSON: ${misplaced(stored) ?? "it can't be read"}` };
  const parsed = parseKeyChanges(json);
  return parsed.ok ? { value: parsed.changes } : { why: parsed.error };
}

function readStartTheme(stored: string): Read<TuiTheme> {
  const parsed = TuiTheme.safeParse(stored);
  return parsed.success
    ? { value: parsed.data }
    : { why: `${JSON.stringify(brief(stored))} is not light or dark` };
}

const READERS = {
  keyMap: readKeys,
  fontFamily: readFontFamily,
  fontSize: readFontSize,
  terminalTheme: readStartTheme,
};

/** Why `stored` can't be used for the setting `name`, or null where it can. */
export function whyUnusable(name: keyof typeof READERS, stored: string): string | null {
  const found = READERS[name](stored);
  return "why" in found ? found.why : null;
}

/** This device's settings from its `storage`. */
export function loadSettings(storage: { read(key: string): string | null }): DeviceSettings {
  const problems: string[] = [];
  const read = <T, U>(key: string, reader: (stored: string) => Read<T>, unset: U): T | U => {
    const stored = storage.read(key);
    if (stored === null) return unset;
    const found = reader(stored);
    if ("value" in found) return found.value;
    problems.push(`${key}: ${found.why}`);
    return unset;
  };
  return {
    keys: read(SETTINGS_KEYS.keyMap, readKeys, NO_CHANGES),
    terminal: {
      optionIsMeta: storage.read(SETTINGS_KEYS.optionIsMeta) === "true",
      fontFamily: read(SETTINGS_KEYS.fontFamily, readFontFamily, null),
      fontSize: read(SETTINGS_KEYS.fontSize, readFontSize, null),
    },
    startTheme: read(SETTINGS_KEYS.terminalTheme, readStartTheme, null),
    problems,
  };
}
