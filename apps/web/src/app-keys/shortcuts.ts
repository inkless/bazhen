import { chordLabel } from "@bazhen/web-ui/chord.ts";
import type { AppAction } from "./actions.ts";
import { APP_KEY_TABLE, KEY_GROUPS, type KeyGroup } from "./table.ts";

/** One action as the shortcut list draws it. */
export interface ShortcutRow {
  readonly action: AppAction;
  readonly label: string;
  readonly chords: readonly string[];
  /** Why its key needs trying on the platform shown, when it does. */
  readonly caveat?: string;
}

export interface ShortcutGroup {
  readonly group: KeyGroup;
  readonly rows: readonly ShortcutRow[];
}

const folded = (text: string) => text.toLocaleLowerCase().replaceAll(/\s+/g, "");

/**
 * The table's actions by group, in its order, as drawn for Apple's keyboards or the others: those
 * whose label or keys, as drawn, hold `filter` (case and spaces aside), and only the groups that
 * keep one.
 */
export function shortcutGroups(filter: string, apple: boolean): ShortcutGroup[] {
  const wanted = folded(filter);
  const holds = (label: string, chords: readonly string[]) =>
    [label, ...chords.map((chord) => chordLabel(chord, apple).shown)].some((text) =>
      folded(text).includes(wanted),
    );
  return KEY_GROUPS.flatMap((group) => {
    const rows = APP_KEY_TABLE.filter(
      (row) => row.group === group && holds(row.label, row.chords),
    ).map(({ action, label, chords, caveats }) => {
      const caveat = caveats?.find((c) => c.apple === apple)?.reason;
      return { action, label, chords, ...(caveat !== undefined && { caveat }) };
    });
    return rows.length === 0 ? [] : [{ group, rows }];
  });
}
