import { isApple } from "@bazhen/web-ui/keys.ts";
import { type KeyboardEvent, createContext, use, useLayoutEffect, useMemo, useRef } from "react";
import { matchAppKey, typesText } from "./match.ts";
import { LIST_KEY_TABLE, type ListKeyRow, type PartKeyRow } from "./table.ts";

/**
 * What the keys of a part of a page do now, by their names in the table; `at` is the place of a
 * row's key among its keys, from 0. One that does nothing now is left out, and is then free for the
 * part around this one.
 */
export type PartKeys<Id extends string = string> = {
  readonly [One in Id]?: ((at: number) => void) | undefined;
};

/** Where in a part focus is: the name its `data-stop` has, or null on nothing that has one. */
export type Stop = string | null;

interface Part {
  readonly keysAt: (stop: Stop, on: HTMLElement) => PartKeys;
  /** Whether a key that waits comes too early to be meant for what is under it now. */
  readonly hold?: ((event: KeyboardEvent) => boolean) | undefined;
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
 */
export function usePart<Id extends string>(
  keysAt: (stop: Stop, on: HTMLElement) => PartKeys<Id>,
  { hold, table = LIST_KEY_TABLE }: Pick<Part, "hold"> & { table?: readonly PartKeyRow[] } = {},
) {
  const around = use(PartContext);
  const own = useRef<Part>({ keysAt, hold });
  // Before the next key, whatever drew it: a key never meets what an earlier draw said.
  useLayoutEffect(() => {
    own.current = { keysAt, hold };
  });
  const inside = useMemo<Around>(() => [own, ...around], [around]);

  const onKeyDownCapture = (event: KeyboardEvent) => {
    const { target, currentTarget } = event;
    if (event.defaultPrevented || !(target instanceof HTMLElement)) return;
    // A part around this one, or what is drawn elsewhere, as a menu is, has its keys pass here too.
    if (target.closest("[data-part]") !== currentTarget || target.matches(TERMINAL)) return;
    const isText = typesText(target);
    const doing = (id: string) => {
      const stop = target.closest<HTMLElement>("[data-stop]")?.dataset["stop"] ?? null;
      for (const { current } of inside) {
        const keys = current.keysAt(stop, target);
        const unlisted = Object.keys(keys).find((key) => !table.some((row) => row.id === key));
        if (unlisted !== undefined)
          throw new Error(`The key "${unlisted}" isn't in the table of keys.`);
        if (keys[id] !== undefined) return keys[id];
      }
      return undefined;
    };
    for (const row of table) {
      const at = placeIn(row, event, isText);
      if (at < 0) continue;
      const isHeld = row.waits === true && inside.some(({ current }) => current.hold?.(event));
      const run = isHeld ? () => {} : doing(row.id);
      if (run === undefined) continue;
      if (isText && row.inText === "edge") {
        atEdge(target, () => doing(row.id)?.(at));
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat || row.repeats === true) run(at);
      return;
    }
  };
  return { part: { "data-part": "", onKeyDownCapture }, inside };
}
