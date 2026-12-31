import { type FocusEvent, type UIEvent, useCallback, useLayoutEffect, useRef } from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import { SETTLE_MS } from "../../shell/keys/wait.ts";
import { wasKeyPressed } from "../../shell/terminal-focus.ts";
import { type NamedTask, taskName } from "../../subjects/tasks.ts";
import { beginOn } from "./cursor.ts";
import type { DrawnRow } from "./drawn-rows.ts";

const idOf = (element: Element) =>
  element.closest("[data-need]")?.getAttribute("data-need") ?? undefined;

/** Whether something the page is used by can point without a press, as a mouse or a trackpad does. */
const hasMouse = () => matchMedia("(any-hover: hover)").matches;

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

/** Moves focus from row `left` to where the one that followed it begins, else the one before, else the pane. */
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
  const to = rows.find((row) => idOf(row) === next);
  if (to === undefined) scrollPaneIn(screen)?.focus();
  else beginOn(to);
}

/**
 * Keeps focus on the screen as the row holding it leaves `rows`: it goes to the row that followed,
 * else to the one before, else to the scroll pane. Focus that has gone elsewhere is left there.
 * `screen` goes on the screen's element. `rows` is undefined until the list has loaded; `tasks`
 * has the task of each agent, by the agent's id.
 *
 * A second click could land on a row that has just moved under the pointer, as the list or a task's
 * title changed, or its pane scrolled with it. `early` says whether a click or tap on row `id` comes
 * within `SETTLE_MS` of that, or of the last one it said so of. The keys have a wait of their own
 * (`wait.ts`), which begins as focus comes to a row; the two restart apart.
 */
export function useKeptFocus(
  rows: readonly DrawnRow[] | undefined,
  tasks: ReadonlyMap<string, NamedTask>,
) {
  const screen = useRef<HTMLElement>(null);
  const held = useRef<string>(undefined);
  const drawn = useRef<readonly Drawn[]>(undefined);
  const shifted = useRef<ReadonlySet<string>>(new Set());
  const movedAt = useRef(-Infinity);
  // Where the pane was last seen scrolled to, so a draw that scrolls it is known.
  const scrolled = useRef(0);

  /**
   * Goes on from the pane to where the first row begins, for a person at a keyboard. Without a mouse
   * there may be none, and the browser can't say: there it takes a key to have been pressed, or the
   * cursor would mark an answer as if it were picked, and go at the first tap.
   */
  const enter = useCallback(() => {
    const first = screen.current?.querySelector<HTMLElement>("[data-need]");
    if (!first || document.activeElement?.matches(":focus-visible") !== true) return;
    if (!hasMouse() && !wasKeyPressed()) return;
    beginOn(first);
  }, []);

  useLayoutEffect(() => {
    if (rows === undefined || screen.current === null) return;
    const before = drawn.current;
    const now = rows.map(({ row: { id, agentId }, ended }) => {
      const task = agentId === null ? undefined : tasks.get(agentId);
      return { id, ended, task: task && taskName(task) };
    });
    drawn.current = now;
    const pane = scrollPaneIn(screen.current);
    // The shell puts focus on the pane as the screen opens, which may be before there is a row.
    if ((before?.length ?? 0) === 0 && now.length > 0 && document.activeElement === pane) enter();
    if (before === undefined) return;
    const left = held.current;
    if (left !== undefined && !now.some(({ id }) => id === left)) {
      held.current = undefined;
      if (document.activeElement === document.body) {
        refocus(screen.current, left, before, now);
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
    shifted.current = new Set([
      ...(waiting ? shifted.current : []),
      ...rowsMoved.map(({ id }) => id),
    ]);
    movedAt.current = at;
  }, [rows, tasks, enter]);

  const early = useCallback((id: string) => {
    const at = performance.now();
    if (!shifted.current.has(id) || at - movedAt.current >= SETTLE_MS) return false;
    movedAt.current = at;
    return true;
  }, []);

  return {
    early,
    screen: {
      ref: screen,
      onFocus: (event: FocusEvent) => {
        held.current = idOf(event.target);
        const isFromElsewhere = screen.current?.contains(event.relatedTarget) !== true;
        if (isFromElsewhere && event.target.matches(".bz-scroll-pane")) enter();
      },
      // The window losing focus leaves the element its own, to have back with the window's.
      onBlur: (event: FocusEvent) => {
        if (document.activeElement !== event.target) held.current = undefined;
      },
      onScrollCapture: (event: UIEvent) => {
        const pane = screen.current === null ? null : scrollPaneIn(screen.current);
        if (pane !== null && event.target === pane) scrolled.current = pane.scrollTop;
      },
    },
  };
}
