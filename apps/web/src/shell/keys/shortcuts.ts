import type { AppKey } from "@bazhen/protocol/web";
import { chordLabel } from "@bazhen/web-ui/chord.ts";
import { browserKeeps } from "./browser.ts";
import { type AppAction, APP_KEY_TABLE, KEY_GROUPS, type KeyGroup } from "./table.ts";

/** One action as the shortcut list draws it. */
export interface ShortcutRow {
  readonly action: AppAction;
  readonly label: string;
  readonly chords: readonly string[];
  /** Why its key needs trying on the platform shown, when it does. */
  readonly caveat?: string;
  /** Why each of its keys that never reaches the page doesn't. */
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

/**
 * The table's actions by group, in its order, with their keys in `bindings`, as drawn for Apple's
 * keyboards or the others: those whose label or keys, as drawn, hold `filter` (case and spaces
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
    const rows = APP_KEY_TABLE.filter((row) => row.group === group)
      .map(({ action, label, chords: defaults, caveats }) => {
        const chords = bindings.find((b) => b.action === action)?.chords ?? [];
        const caveat = chords.some((chord) => chord === defaults[0])
          ? caveats?.find((c) => c.apple === apple)?.reason
          : undefined;
        return {
          action,
          label,
          chords,
          ...(caveat !== undefined && { caveat }),
          unreachable: chords.flatMap((chord) => unreachable(chord, apple) ?? []),
        };
      })
      .filter((row) => holds(row.label, row.chords));
    return rows.length === 0 ? [] : [{ group, rows }];
  });
}
