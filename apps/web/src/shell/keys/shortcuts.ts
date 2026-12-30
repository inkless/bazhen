import type { AppKey } from "@bazhen/protocol/web";
import { chordLabel } from "@bazhen/web-ui/chord.ts";
import type { KeyMap } from "../../terminal/keymap.ts";
import { pressOf } from "./bindings.ts";
import { browserKeeps } from "./browser.ts";
import {
  type AppAction,
  APP_KEY_TABLE,
  defaultBindings,
  isProjectAction,
  KEY_GROUPS,
  type KeyGroup,
  LIST_KEY_TABLE,
  type ListKeyRow,
  PROJECT_PLACES,
} from "./table.ts";

/** One action, one of a list's own keys, or a chord a terminal is sent text for, as the shortcut list draws it. */
export interface ShortcutRow {
  readonly id: AppAction | "projects" | ListKeyRow["id"] | `terminal.${string}`;
  readonly label: string;
  readonly chords: readonly string[];
  /** For a row that stands for several, each a digit on from the one before: the last's `chords`. */
  readonly through?: readonly string[];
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
function unreachable(chord: string, apple: boolean, desktop: boolean): string | undefined {
  if (isF6(chord)) return "F6 moves between the parts of the page.";
  return kept(chord, apple, desktop);
}

function kept(chord: string, apple: boolean, desktop: boolean): string | undefined {
  // A terminal's chord names what Shift types, as `{`; the browser's name the key it is typed with.
  if (desktop || !browserKeeps(pressOf(chord, apple) ?? chord, apple)) return undefined;
  return `The browser keeps ${chordLabel(chord, apple).shown} for its tabs and windows.`;
}

/** The app actions that have `chord`, a list's own key, and so take it before the list. */
function takenBy(chord: string, apple: boolean, bindings: readonly AppKey[]): string[] {
  const press = pressOf(chord, apple);
  return APP_KEY_TABLE.filter((row) =>
    bindings
      .find((b) => b.action === row.action)
      ?.chords.some((own) => pressOf(own, apple) === press),
  ).map((row) => `${row.label} has ${chordLabel(chord, apple).shown} too, and takes it first.`);
}

/** A group's app actions, with their keys in `bindings`. */
function appRows(
  group: KeyGroup,
  apple: boolean,
  bindings: readonly AppKey[],
  desktop: boolean,
): ShortcutRow[] {
  return APP_KEY_TABLE.filter((row) => row.group === group).map(({ action, label, caveats }) => {
    const chords = bindings.find((b) => b.action === action)?.chords ?? [];
    // Each is of a browser or its extensions, which the desktop window hasn't.
    const caveat = !desktop
      ? caveats?.find((c) => c.apple === apple && chords.includes(c.chord))?.reason
      : undefined;
    return {
      id: action,
      label,
      chords,
      ...(caveat !== undefined && { caveat }),
      unreachable: chords.flatMap((chord) => unreachable(chord, apple, desktop) ?? []),
    };
  });
}

/** `rows` with the projects' in one, if each has its default keys on the platform shown. */
function withProjectsAsOne(
  rows: readonly ShortcutRow[],
  defaults: readonly AppKey[],
): readonly ShortcutRow[] {
  const theirs = rows.filter(({ id }) => isProjectAction(id));
  const areDefaults =
    theirs.length === PROJECT_PLACES.length &&
    theirs.every(({ id, chords, unreachable: why }) => {
      const own = defaults.find(({ action }) => action === id)?.chords;
      return why.length === 0 && own?.join(" ") === chords.join(" ");
    });
  const [first] = theirs;
  const through = theirs.at(-1)?.chords;
  if (!areDefaults || first === undefined || through === undefined) return rows;
  const one: ShortcutRow = {
    ...first,
    id: "projects",
    label: `Switch to project 1 to ${PROJECT_PLACES.length}`,
    through,
  };
  return rows.flatMap((row) => (row === first ? one : isProjectAction(row.id) ? [] : row));
}

/** A group's keys that a list handles itself. */
function listRows(group: KeyGroup, apple: boolean, bindings: readonly AppKey[]): ShortcutRow[] {
  return LIST_KEY_TABLE.filter((row) => row.group === group).map((row) => {
    const { id, label, appleChords } = row;
    const chords = (apple ? appleChords : undefined) ?? row.chords;
    return {
      id,
      label,
      chords,
      unreachable: chords.flatMap((chord) => takenBy(chord, apple, bindings)),
    };
  });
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
function terminalRows(
  apple: boolean,
  bindings: readonly AppKey[],
  keyMap: KeyMap,
  desktop: boolean,
): ShortcutRow[] {
  return [...keyMap].map(([chord, text]) => ({
    id: `terminal.${chord}`,
    label: sends(text),
    chords: [chord],
    unreachable: [
      kept(chord, apple, desktop) ?? [],
      takenFromTerminal(chord, apple, bindings),
    ].flat(),
  }));
}

/**
 * The tables' rows by group, in their order, a group's app actions before its lists' own keys, as
 * drawn for Apple's keyboards or the others: those whose label or keys, as drawn, hold `filter` (case and spaces
 * aside), and only the groups that keep one. A caveat is about a default key, so it goes with it.
 * The projects' keys are one row while they are the defaults, unless `filter` is in some of them alone.
 */
export function shortcutGroups(
  filter: string,
  apple: boolean,
  bindings: readonly AppKey[],
  keyMap: KeyMap,
  desktop: boolean,
): ShortcutGroup[] {
  const wanted = folded(filter);
  const holds = ({ label, chords }: ShortcutRow) => {
    const keys = chords.map((chord) => chordLabel(chord, apple).shown);
    return [label, ...keys].some((text) => folded(text).includes(wanted));
  };
  return KEY_GROUPS.flatMap((group) => {
    const all = [
      ...appRows(group, apple, bindings, desktop),
      ...(group === "In a terminal" ? terminalRows(apple, bindings, keyMap, desktop) : []),
      ...listRows(group, apple, bindings),
    ];
    // One the filter doesn't hold may still stand for a key it does, as "project 3".
    const rows = withProjectsAsOne(all, defaultBindings(apple, desktop)).flatMap((row) => {
      if (holds(row)) return [row];
      return row.id === "projects"
        ? all.filter((one) => isProjectAction(one.id) && holds(one))
        : [];
    });
    return rows.length === 0 ? [] : [{ group, rows }];
  });
}
