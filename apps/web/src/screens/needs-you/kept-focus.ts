import {
  type FocusEvent,
  type KeyboardEvent,
  type UIEvent,
  useCallback,
  useLayoutEffect,
  useRef,
} from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import { type NamedTask, taskName } from "../../subjects/tasks.ts";
import type { DrawnRow } from "./drawn-rows.ts";

/** How long a row ignores an answer nobody can have meant for it: as long as a double click may take. */
export const SETTLE_MS = 500;

/** Whether `event` presses the button focus is on. */
const pressesButton = ({ key, target }: KeyboardEvent) =>
  (key === "Enter" || key === " ") &&
  target instanceof Element &&
  target.closest("button") !== null;

const idOf = (element: Element) =>
  element.closest("[data-need]")?.getAttribute("data-need") ?? undefined;

/**
 * A row as drawn: which it is, whether it says it has ended, and the title of its agent's task,
 * either of which may take it more lines.
 */
interface Drawn {
  readonly id: string;
  readonly ended: boolean;
  readonly task: string | undefined;
}

/** The rows of `now` that may be where another was: all from the first place it differs. */
function movedRows(before: readonly Drawn[], now: readonly Drawn[]) {
  const first = now.findIndex(({ id, ended, task }, at) => {
    const was = before[at];
    return was?.id !== id || was.ended !== ended || was.task !== task;
  });
  return first < 0 ? [] : now.slice(first);
}

/** Moves focus from row `left` to the one that followed it, else the one before, else the pane. */
function refocus(
  screen: HTMLElement,
  left: string,
  before: readonly Drawn[],
  now: readonly Drawn[],
) {
  const at = before.findIndex(({ id }) => id === left);
  const stays = ({ id }: Drawn) => now.some((row) => row.id === id);
  const next = (before.slice(at + 1).find(stays) ?? before.slice(0, at).findLast(stays))?.id;
  const rows = [...screen.querySelectorAll<HTMLElement>("[data-need]")];
  (rows.find((row) => idOf(row) === next) ?? scrollPaneIn(screen))?.focus();
}

/**
 * Keeps focus on the screen as the row holding it leaves `rows`: it goes to the row that followed,
 * else to the one before, else to the scroll pane. Focus that has gone elsewhere is left there.
 * `screen` goes on the screen's element. `rows` is undefined until the list has loaded; `tasks`
 * has the task of each agent, by the agent's id.
 *
 * A key that `acts` pressed twice could so act on a row the person hasn't read, if the first press
 * closed the row before it. So no row gets one of them, nor a press of its buttons by key, until
 * `SETTLE_MS` have passed since a row was given focus, or since the last one kept from a row. Other
 * keys go on working, and end the wait no sooner.
 *
 * A second click could likewise land on a row that has just moved under the pointer, as the list
 * or a task's title changed, or its pane scrolled with it. `early` says whether a click or tap on
 * row `id` comes within `SETTLE_MS` of that, or of the last one it said so of. The two waits
 * restart apart.
 */
export function useKeptFocus(
  rows: readonly DrawnRow[] | undefined,
  tasks: ReadonlyMap<string, NamedTask>,
  acts: (event: KeyboardEvent) => boolean,
) {
  const screen = useRef<HTMLElement>(null);
  const held = useRef<string>(undefined);
  const drawn = useRef<readonly Drawn[]>(undefined);
  const settling = useRef(-Infinity);
  const moved = useRef<ReadonlySet<string>>(new Set());
  const movedAt = useRef(-Infinity);
  // Where the pane was last seen scrolled to, so a draw that scrolls it is known.
  const scrolled = useRef(0);

  useLayoutEffect(() => {
    if (rows === undefined || screen.current === null) return;
    const before = drawn.current;
    const now = rows.map(({ row: { id, agentId }, ended }) => {
      const task = agentId === null ? undefined : tasks.get(agentId);
      return { id, ended, task: task && taskName(task) };
    });
    drawn.current = now;
    if (before === undefined) return;
    const left = held.current;
    if (left !== undefined && !now.some(({ id }) => id === left)) {
      held.current = undefined;
      if (document.activeElement === document.body) {
        refocus(screen.current, left, before, now);
        settling.current = performance.now();
      }
    }
    // Read after focus has moved, which may itself scroll the pane.
    const top = scrollPaneIn(screen.current)?.scrollTop ?? 0;
    const differ = movedRows(before, now);
    const changed = before.length !== now.length || differ.length > 0;
    const rowsMoved = changed && top !== scrolled.current ? now : differ;
    scrolled.current = top;
    if (rowsMoved.length === 0) return;
    const at = performance.now();
    const waiting = at - movedAt.current < SETTLE_MS;
    moved.current = new Set([...(waiting ? moved.current : []), ...rowsMoved.map(({ id }) => id)]);
    movedAt.current = at;
  }, [rows, tasks]);

  const early = useCallback((id: string) => {
    const at = performance.now();
    if (!moved.current.has(id) || at - movedAt.current >= SETTLE_MS) return false;
    movedAt.current = at;
    return true;
  }, []);

  return {
    early,
    screen: {
      ref: screen,
      onFocus: (event: FocusEvent) => {
        held.current = idOf(event.target);
      },
      // The window losing focus leaves the element its own, to have back with the window's.
      onBlur: (event: FocusEvent) => {
        if (document.activeElement !== event.target) held.current = undefined;
      },
      onScrollCapture: (event: UIEvent) => {
        const pane = screen.current === null ? null : scrollPaneIn(screen.current);
        if (pane !== null && event.target === pane) scrolled.current = pane.scrollTop;
      },
      onKeyDownCapture: (event: KeyboardEvent) => {
        if (event.timeStamp - settling.current >= SETTLE_MS) return;
        if (!acts(event) && !pressesButton(event)) return;
        settling.current = event.timeStamp;
        event.preventDefault();
        event.stopPropagation();
      },
    },
  };
}
