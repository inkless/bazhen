import type { AppKey } from "@bazhen/protocol/web";
import { chordLabel } from "@bazhen/web-ui/chord.ts";
import { canonical } from "@bazhen/web-ui/keys.ts";
import { browserKeeps } from "./browser.ts";
import {
  type AppAction,
  APP_KEY_TABLE,
  KEY_GROUPS,
  type KeyGroup,
  LIST_KEY_TABLE,
  type ListKeyRow,
} from "./table.ts";

/** One action, or one of a list's own keys, as the shortcut list draws it. */
export interface ShortcutRow {
  readonly id: AppAction | ListKeyRow["id"];
  readonly label: string;
  readonly chords: readonly string[];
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

/** Why the page never gets `chord` as an app key, or undefined when it may. */
function unreachable(chord: string, apple: boolean): string | undefined {
  if (chord.split("+").at(-1) === "f6") return "F6 moves between the parts of the page.";
  if (!browserKeeps(chord, apple)) return undefined;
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

/**
 * The tables' rows by group, in their order, a group's app actions before its lists' own keys, as
 * drawn for Apple's keyboards or the others: those whose label or keys, as drawn, hold `filter` (case and spaces
 * aside), and only the groups that keep one. A caveat is about a default key, so it goes with it.
 */
export function shortcutGroups(
  filter: string,
  apple: boolean,
  bindings: readonly AppKey[],
): ShortcutGroup[] {
  const wanted = folded(filter);
  const holds = (label: string, chords: readonly string[]) =>
    [label, ...chords.map((chord) => chordLabel(chord, apple).shown)].some((text) =>
      folded(text).includes(wanted),
    );
  return KEY_GROUPS.flatMap((group) => {
    const rows = [...appRows(group, apple, bindings), ...listRows(group, apple, bindings)].filter(
      (row) => holds(row.label, row.chords),
    );
    return rows.length === 0 ? [] : [{ group, rows }];
  });
}
