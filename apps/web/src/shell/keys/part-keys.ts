import { isApple } from "@bazhen/web-ui/keys.ts";
import type { KeyboardEvent } from "react";
import { matchAppKey, typesText } from "./match.ts";
import { LIST_KEY_TABLE, type PartKeyRow } from "./table.ts";

/**
 * What the keys of a part of a page do now, by their names in the table; `at` is a digit's place,
 * from 0. One that does nothing now is left out, and is then free for the part around this one.
 */
export type PartKeys<Id extends string> = {
  readonly [One in Id]?: ((at: number) => void) | undefined;
};

/** Where a terminal takes its keys. */
const TERMINAL = ".xterm-helper-textarea";

const chordsOf = ({ chords, appleChords, upTo }: PartKeyRow, apple: boolean) =>
  upTo === undefined
    ? ((apple ? appleChords : undefined) ?? chords)
    : Array.from({ length: upTo }, (_, at) => String(at + 1));

/** Which of a row's keys `event` is, from 0, or -1. A key that types text where focus is is none. */
function placeIn(row: PartKeyRow, { nativeEvent, target }: KeyboardEvent): number {
  const apple = isApple(navigator.userAgent);
  const typing = target instanceof Element && typesText(target);
  return chordsOf(row, apple).findIndex(
    (chord) =>
      matchAppKey(nativeEvent, [{ action: row.id, chords: [chord] }], apple, typing) !== null,
  );
}

/** Whether `event` is a key of `table` that waits on what has just come under it. */
export const isWaitingKey = (
  event: KeyboardEvent,
  table: readonly PartKeyRow[] = LIST_KEY_TABLE,
): boolean => table.some((row) => row.waits === true && placeIn(row, event) >= 0);

/**
 * Does what the key of `event` is for in a part of a page, from the part's `onKeyDown`. The part
 * nearest to focus is asked first, as the event goes up from there, and what it takes no other
 * does. The app's own keys, a terminal's and what types text come before any part's. A held key
 * counts once.
 */
export function takePartKey<Id extends string>(
  event: KeyboardEvent,
  keys: PartKeys<Id>,
  table: readonly PartKeyRow<Id>[],
): void {
  const unlisted = Object.keys(keys).find((id) => !table.some((row) => row.id === id));
  if (unlisted !== undefined) throw new Error(`The key "${unlisted}" isn't in the table of keys.`);
  const { target, currentTarget } = event;
  if (event.defaultPrevented || !(target instanceof Element)) return;
  // What is drawn elsewhere, as a menu is, has its keys pass here too, and they are its own.
  if (!currentTarget.contains(target) || target.matches(TERMINAL)) return;
  for (const row of table) {
    const run = keys[row.id];
    const at = run === undefined ? -1 : placeIn(row, event);
    if (run === undefined || at < 0) continue;
    event.preventDefault();
    if (!event.repeat) run(at);
    return;
  }
}
