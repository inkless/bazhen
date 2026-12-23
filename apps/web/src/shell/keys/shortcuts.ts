import type { AppKey } from "@bazhen/protocol/web";
import { chordLabel } from "@bazhen/web-ui/chord.ts";
import { canonical } from "@bazhen/web-ui/keys.ts";
import type { KeyMap } from "../../terminal/keymap.ts";
import { pressOf } from "./bindings.ts";
import { browserKeeps } from "./browser.ts";
import {
  type AppAction,
  APP_KEY_TABLE,
  KEY_GROUPS,
  type KeyGroup,
  LIST_KEY_TABLE,
  type ListKeyRow,
} from "./table.ts";

/** One action, one of a list's own keys, or a chord a terminal is sent text for, as the shortcut list draws it. */
export interface ShortcutRow {
  readonly id: AppAction | ListKeyRow["id"] | `terminal.${string}`;
  readonly label: string;
  readonly chords: readonly string[];
  /** Its keys are pressed one after the other, and drawn as "G then N". */
  readonly inTurn?: true;
  /** Why its key needs trying on the platform shown, when it does. */
  readonly caveat?: string;
  /** Why each of its keys that never gets to it doesn't. */
  readonly unreachable: readonly string[];
}

export interface ShortcutGroup {
  readonly group: KeyGroup;
  readonly rows: readonly ShortcutRow[];
}

const folded = (text: string) => text.toLocaleLowerCase().replaceAll(/\s+/g, "");

const isF6 = (chord: string) => chord.split("+").at(-1) === "f6";

/** Why the page never gets `chord` as an app key, or undefined when it may. */
function unreachable(chord: string, apple: boolean): string | undefined {
  if (isF6(chord)) return "F6 moves between the parts of the page.";
  return kept(chord, apple);
}

function kept(chord: string, apple: boolean): string | undefined {
  // A terminal's chord names what Shift types, as `{`; the browser's name the key it is typed with.
  if (!browserKeeps(pressOf(chord, apple) ?? chord, apple)) return undefined;
  return `The browser keeps ${chordLabel(chord, apple).shown} for its tabs and windows.`;
}

/** The app actions that have `chord`, a list's own key, and so take it before the list. */
function takenBy(chord: string, apple: boolean, bindings: readonly AppKey[]): string[] {
  return APP_KEY_TABLE.filter((row) =>
    bindings
      .find((b) => b.action === row.action)
      ?.chords.some((own) => canonical(own, "app") === chord),
  ).map((row) => `${row.label} has ${chordLabel(chord, apple).shown} too, and takes it first.`);
}

/** A group's app actions, with their keys in `bindings`. */
function appRows(group: KeyGroup, apple: boolean, bindings: readonly AppKey[]): ShortcutRow[] {
  return APP_KEY_TABLE.filter((row) => row.group === group).map(
    ({ action, label, chords: defaults, caveats }) => {
      const chords = bindings.find((b) => b.action === action)?.chords ?? [];
      const caveat = chords.some((chord) => chord === defaults[0])
        ? caveats?.find((c) => c.apple === apple)?.reason
        : undefined;
      return {
        id: action,
        label,
        chords,
        ...(caveat !== undefined && { caveat }),
        unreachable: chords.flatMap((chord) => unreachable(chord, apple) ?? []),
      };
    },
  );
}

/** A group's keys that a list handles itself. */
function listRows(group: KeyGroup, apple: boolean, bindings: readonly AppKey[]): ShortcutRow[] {
  return LIST_KEY_TABLE.filter((row) => row.group === group).map((row) => ({
    ...row,
    unreachable: row.chords.flatMap((chord) => takenBy(chord, apple, bindings)),
  }));
}

/** What a chord sends, never quoted: it is the person's own text, which may be a secret. */
function sends(text: string): string {
  if (text === "\x1b\r") return "New line";
  if (text === "\x1b") return "Escape";
  return text === "" ? "Sends nothing" : "Sends your text";
}

/**
 * The app actions that take terminal chord `chord` before the terminal gets it. In a terminal only
 * a key with Ctrl, Alt or Meta is the app's, and F6 never is.
 */
function takenFromTerminal(chord: string, apple: boolean, bindings: readonly AppKey[]): string[] {
  if (isF6(chord) || !/(^|\+)(ctrl|alt|meta)\+/.test(chord)) return [];
  const press = pressOf(chord, apple);
  return APP_KEY_TABLE.filter((row) =>
    bindings
      .find((b) => b.action === row.action)
      ?.chords.some((own) => pressOf(own, apple) === press),
  ).map(({ label, boundWhile }) =>
    boundWhile === undefined
      ? `The app takes it first, for ${label}.`
      : `The app takes it first, for ${label}, ${boundWhile}.`,
  );
}

/** The chords a terminal is sent text for. */
function terminalRows(apple: boolean, bindings: readonly AppKey[], keyMap: KeyMap): ShortcutRow[] {
  return [...keyMap].map(([chord, text]) => ({
    id: `terminal.${chord}`,
    label: sends(text),
    chords: [chord],
    unreachable: [kept(chord, apple) ?? [], takenFromTerminal(chord, apple, bindings)].flat(),
  }));
}

/**
 * The tables' rows by group, in their order, a group's app actions before its lists' own keys, as
 * drawn for Apple's keyboards or the others: those whose label or keys, as drawn, hold `filter` (case and spaces
 * aside), and only the groups that keep one. A caveat is about a default key, so it goes with it.
 */
export function shortcutGroups(
  filter: string,
  apple: boolean,
  bindings: readonly AppKey[],
  keyMap: KeyMap,
): ShortcutGroup[] {
  const wanted = folded(filter);
  const holds = ({ label, chords, inTurn }: ShortcutRow) => {
    const keys = chords.map((chord) => chordLabel(chord, apple).shown);
    return [label, ...(inTurn === true ? [keys.join(" then ")] : keys)].some((text) =>
      folded(text).includes(wanted),
    );
  };
  return KEY_GROUPS.flatMap((group) => {
    const rows = [
      ...appRows(group, apple, bindings),
      ...(group === "In a terminal" ? terminalRows(apple, bindings, keyMap) : []),
      ...listRows(group, apple, bindings),
    ].filter(holds);
    return rows.length === 0 ? [] : [{ group, rows }];
  });
}
