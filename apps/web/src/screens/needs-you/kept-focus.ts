import { useCallback, useLayoutEffect, useRef } from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import { isPersonsMove, useMove } from "../../shell/router.tsx";
import { lastPress } from "../../shell/terminal-focus.ts";
import type { NamedTask } from "../../subjects/tasks.ts";
import { beginOn } from "./cursor.ts";
import type { DrawnRow } from "./drawn-rows.ts";
import { useLeftFocus } from "./left-focus.ts";
import { useMovedRows } from "./moved-rows.ts";

/** Whether something the page is used by can point without a press, as a mouse or a trackpad does. */
const hasMouse = () => matchMedia("(any-hover: hover)").matches;

/**
 * Whether who comes to the screen has the cursor marked there. Without a mouse there may be no
 * keyboard, and it would mark an answer as if picked.
 */
const isMarked = () => isPersonsMove() && (hasMouse() || lastPress() === "key");

/**
 * Puts the cursor on the first row, seen, for whoever moves to the screen, by a key, a click or a load
 * of the page, or asks for it where they are at it, unless they see the cursor in it then. `begin` does
 * so as the shell takes focus to the screen's pane, but on the row focus is on or fell from, if any.
 *
 * Keeps focus on the screen as the row holding it leaves `rows`: it goes to where the row that
 * followed begins, else the one before, else to the scroll pane. `screen` goes on the screen's
 * element. `rows` is undefined until the list has loaded; `tasks` has the task of each agent, by the
 * agent's id. `early` is for a row's clicks: see `useMovedRows`.
 */
export function useKeptFocus(
  rows: readonly DrawnRow[] | undefined,
  tasks: ReadonlyMap<string, NamedTask>,
) {
  const screen = useRef<HTMLElement>(null);
  /** Whether the person is on the pane only until there is a row to go on to. */
  const isComing = useRef(false);
  const move = useMove();
  const moved = useRef<string>(undefined);

  /** Goes on from the pane to where the row `id` begins, or the first. Who has gone elsewhere stays there. */
  const goIn = useCallback((id?: string) => {
    const pane = screen.current && scrollPaneIn(screen.current);
    if (document.activeElement !== pane) isComing.current = false;
    const cards = [...(pane?.querySelectorAll<HTMLElement>("[data-need]") ?? [])];
    const to = cards.find((card) => card.dataset["need"] === id) ?? cards[0];
    if (!isComing.current || to === undefined) return;
    isComing.current = false;
    beginOn(to, true);
  }, []);

  const comeTo = useCallback(
    (id?: string) => {
      isComing.current = isMarked();
      if (screen.current !== null) scrollPaneIn(screen.current)?.focus();
      goIn(id);
    },
    [goIn],
  );

  useLayoutEffect(() => {
    if (moved.current === move) return;
    moved.current = move;
    const pane = screen.current && scrollPaneIn(screen.current);
    if (isMarked() && pane?.querySelector(":focus-visible") === null) comeTo();
  }, [move, comeTo]);

  useLayoutEffect(() => {
    if (rows !== undefined) goIn();
  }, [rows, goIn]);

  const goOn = useCallback((to: HTMLElement | undefined) => {
    if (to !== undefined) beginOn(to);
    else if (screen.current !== null) {
      // The next to come is gone on to where the last was done with by a key.
      isComing.current = lastPress() === "key";
      scrollPaneIn(screen.current)?.focus();
    }
  }, []);
  const { handlers, heldRow } = useLeftFocus(rows, screen, goOn);
  // After focus has moved, which may itself scroll the pane.
  const early = useMovedRows(rows, tasks, screen, scrollPaneIn);
  const begin = useCallback(() => comeTo(heldRow()), [comeTo, heldRow]);

  return { early, begin, screen: { ref: screen, ...handlers } };
}
