import { isApple } from "@bazhen/web-ui/keys.ts";
import { type KeyboardEvent, createContext, use, useLayoutEffect, useMemo, useRef } from "react";
import { matchAppKey, typesText } from "./match.ts";
import { isInSight, putOn, stopIn } from "./stops.ts";
import { LIST_KEY_TABLE, type ListKeyRow, type PartKeyRow } from "./table.ts";
import { type Wait, useWait } from "./wait.ts";

/** What a key does; `at` is its place among the keys of its row, from 0, and `isHeld` says that it repeats. */
type Run = (at: number, isHeld: boolean) => void;

/**
 * What the keys of a part of a page do now, by their names in the table. One that does nothing now is
 * left out, and is then free for the part around this one.
 *
 * One that answers does so only where what it presses is in sight. Else it goes there, for the next press
 * to do it. That is what has focus, or the stop it says it `presses`.
 */
export type PartKeys<Id extends string = string> = {
  readonly [One in Id]?: Run | { readonly presses: string; readonly run: Run } | undefined;
};

/** Where in a part focus is: the name its `data-stop` has, or null on nothing that has one. */
export type Stop = string | null;

interface Part {
  readonly keysAt: (stop: Stop, on: HTMLElement) => PartKeys;
  readonly wait: Wait;
}

type Around = readonly { readonly current: Part }[];

/** The parts around this one, the nearest first. A part with others in it gives them `inside`. */
export const PartContext = createContext<Around>([]);

/** Where a terminal takes its keys. */
const TERMINAL = ".xterm-helper-textarea";

const chordsOf = ({ chords, appleChords, upTo }: PartKeyRow, apple: boolean) =>
  upTo === undefined
    ? ((apple ? appleChords : undefined) ?? chords)
    : Array.from({ length: upTo }, (_, at) => String(at + 1));

/** Which of a row's keys `event` is, from 0, or -1. A key that types text where focus is is none. */
function placeIn(row: PartKeyRow, { nativeEvent }: KeyboardEvent, isText: boolean): number {
  const apple = isApple(navigator.userAgent);
  const typing = isText && row.inText === undefined;
  return chordsOf(row, apple).findIndex(
    (chord) =>
      matchAppKey(nativeEvent, [{ action: row.id, chords: [chord] }], apple, typing) !== null,
  );
}

/** The first key of the row `id`, as a button that does the same shows it. */
export function partChord(id: ListKeyRow["id"]): string {
  const row = LIST_KEY_TABLE.find((one) => one.id === id);
  return (row && chordsOf(row, isApple(navigator.userAgent))[0]) ?? "";
}

/** Where the caret is in a text field, or undefined for one that has none, as a list of choices. */
const caretOf = (field: Element) =>
  (field instanceof HTMLTextAreaElement || field instanceof HTMLInputElement) &&
  field.selectionStart !== null
    ? `${field.selectionStart} ${field.selectionEnd}`
    : undefined;

/** What Enter and Space press by themselves, whatever else is held. A link is none: it answers nothing. */
const PRESSED = "button";
const presses = ({ key }: KeyboardEvent, on: Element) =>
  (key === "Enter" || key === " ") && on.matches(PRESSED);

/** Calls `leave` if the key just pressed in a field moves no caret, which only the browser knows. */
function atEdge(field: Element, leave: () => void): void {
  const before = caretOf(field);
  if (before === undefined) return;
  setTimeout(() => {
    if (before === caretOf(field) && document.activeElement === field) leave();
  });
}

/**
 * Has a part of a page take the keys of `table` while focus is in it: `keysAt` says what each does
 * now, with focus on the stop given. `part` goes on the part's element.
 *
 * The part nearest to focus is asked first, then those around it. It takes a key on its way down to
 * what has focus, as a button would take Enter and Space for its own before it came up again; what no
 * part takes goes on there. The app's own keys, a terminal's and what types text come before any
 * part's. A held key counts once, but for one that `repeats`.
 *
 * A key that `waits`, and a press of the browser's own, answer nothing that has just come up
 * (`wait.ts`), nor what isn't in sight. The outermost part keeps that wait for all in it, and tells
 * `onEarly` of each key it held.
 */
export function usePart<Id extends string>(
  keysAt: (stop: Stop, on: HTMLElement) => PartKeys<Id>,
  { onEarly, table = LIST_KEY_TABLE }: { onEarly?: () => void; table?: readonly PartKeyRow[] } = {},
) {
  const around = use(PartContext);
  const wait = useWait(onEarly);
  const own = useRef<Part>({ keysAt, wait });
  // Before the next key, whatever drew it: a key never meets what an earlier draw said.
  useLayoutEffect(() => {
    own.current = { keysAt, wait };
  });
  const inside = useMemo<Around>(() => [own, ...around], [around]);

  const onKeyDownCapture = (event: KeyboardEvent) => {
    const { target, currentTarget } = event;
    if (event.defaultPrevented || !(target instanceof HTMLElement)) return;
    // A part around this one, or what is drawn elsewhere, as a menu is, has its keys pass here too.
    if (target.closest("[data-part]") !== currentTarget || target.matches(TERMINAL)) return;
    const isText = typesText(target);
    const { holds, begin } = (inside.at(-1)?.current ?? own.current).wait;
    const take = () => {
      event.preventDefault();
      event.stopPropagation();
    };
    /** Whether a key may press `stop` now. The first goes to one that isn't in sight. */
    const mayPress = (stop: HTMLElement) => {
      if (holds(event)) return false;
      if (isInSight(stop)) return true;
      putOn(stop);
      begin();
      return false;
    };
    const doing = (id: string) => {
      const stop = target.closest<HTMLElement>("[data-stop]")?.dataset["stop"] ?? null;
      let part: Element | null | undefined = currentTarget;
      for (const { current } of inside) {
        const keys = current.keysAt(stop, target);
        const unlisted = Object.keys(keys).find((key) => !table.some((row) => row.id === key));
        if (unlisted !== undefined)
          throw new Error(`The key "${unlisted}" isn't in the table of keys.`);
        const does = keys[id];
        if (typeof does === "function") return { run: does, pressed: target };
        // One that isn't there, as a button that can't be pressed now, is none to ask about.
        if (does !== undefined)
          return { run: does.run, pressed: (part && stopIn(part, does.presses)) ?? target };
        part = part?.parentElement?.closest("[data-part]");
      }
      return undefined;
    };
    for (const row of table) {
      const at = placeIn(row, event, isText);
      const does = at < 0 ? undefined : doing(row.id);
      if (does === undefined) continue;
      if (isText && row.inText === "edge") {
        // One held to get to the end of a text stops there.
        if (!event.repeat) atEdge(target, () => doing(row.id)?.run(at, false));
        return;
      }
      take();
      if (row.waits === true && !mayPress(does.pressed)) return;
      if (event.repeat && row.repeats !== true) return;
      const before = document.activeElement;
      does.run(at, event.repeat);
      // It went to a button, which the same key pressed again would press.
      const now = document.activeElement;
      if (row.waits === true && now !== before && now?.matches(PRESSED) === true) begin();
      return;
    }
    if (presses(event, target) && (!mayPress(target) || event.repeat)) take();
  };
  const onFocusCapture = around.length === 0 ? wait.arrive : undefined;
  return { part: { "data-part": "", onKeyDownCapture, onFocusCapture }, inside };
}
