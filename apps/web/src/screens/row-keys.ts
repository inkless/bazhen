import type { KeyboardEvent } from "react";
import { typesText } from "../shell/keys/match.ts";

/** How far each key that steps through a list's rows goes. */
export type Steps = Readonly<Record<string, 1 | -1>>;

export const ARROWS: Steps = { ArrowDown: 1, ArrowUp: -1 };

const SCREEN_STEPS: Steps = { ...ARROWS, j: 1, k: -1 };

const HELD = ["ctrlKey", "altKey", "metaKey", "shiftKey"] as const;

/** Whether `event` is a key pressed alone: with no modifier, and not to an IME as it composes. */
export function alone(event: KeyboardEvent): boolean {
  const { isComposing, keyCode } = event.nativeEvent;
  return !isComposing && keyCode !== 229 && !HELD.some((modifier) => event[modifier]);
}

/**
 * The row `key` steps to by `steps` from row `at` of `count`, round from either end, or undefined
 * for a key that steps nowhere. From no row, an `at` of -1, it is the first going down and the last
 * going up.
 */
export function rowAfter(steps: Steps, key: string, at: number, count: number): number | undefined {
  const by = Object.hasOwn(steps, key) ? steps[key] : undefined;
  if (by === undefined || count === 0) return undefined;
  if (at < 0) return by === 1 ? 0 : count - 1;
  return (at + by + count) % count;
}

/**
 * Moves focus by J, K and the arrows among the rows `selector` finds in the screen `event` is
 * handled on, from the row holding focus. The arrows also lead from the screen's search box down to
 * the first row, and back up. A key with a modifier, typed in a text field, taken already, or
 * pressed in an overlay the screen opened is left alone.
 */
export function stepRows(event: KeyboardEvent<HTMLElement>, selector: string): void {
  const { target, currentTarget: screen, key } = event;
  if (event.defaultPrevented || !alone(event)) return;
  if (!(target instanceof HTMLElement) || !screen.contains(target)) return;
  const box = screen.querySelector<HTMLElement>("[type=search]");
  const isInBox = target === box && key === "ArrowDown";
  if (typesText(target) && !isInBox) return;
  const rows = [...screen.querySelectorAll<HTMLElement>(selector)];
  const at = rows.findIndex((row) => row.contains(target));
  const to = rowAfter(SCREEN_STEPS, key, at, rows.length);
  if (to === undefined) return;
  event.preventDefault();
  const next = box !== null && at === 0 && key === "ArrowUp" ? box : rows[to];
  next?.focus();
}
