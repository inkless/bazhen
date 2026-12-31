import { type FocusEvent, useCallback, useLayoutEffect, useRef } from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import { wasKeyPressed } from "../../shell/terminal-focus.ts";
import type { NamedTask } from "../../subjects/tasks.ts";
import { beginOn } from "./cursor.ts";
import type { DrawnRow } from "./drawn-rows.ts";
import { useLeftFocus } from "./left-focus.ts";
import { useMovedRows } from "./moved-rows.ts";

/** Whether something the page is used by can point without a press, as a mouse or a trackpad does. */
const hasMouse = () => matchMedia("(any-hover: hover)").matches;

/**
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
  const isFilled = useRef(false);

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
    const wasFilled = isFilled.current;
    isFilled.current = rows.length > 0;
    // The shell puts focus on the pane as the screen opens, which may be before there is a row.
    const isOnPane = document.activeElement === scrollPaneIn(screen.current);
    if (!wasFilled && isFilled.current && isOnPane) enter();
  }, [rows, enter]);

  const goOn = useCallback((to: HTMLElement | undefined) => {
    if (to !== undefined) beginOn(to);
    else if (screen.current !== null) scrollPaneIn(screen.current)?.focus();
  }, []);
  const left = useLeftFocus(rows, screen, goOn);
  // After focus has moved, which may itself scroll the pane.
  const early = useMovedRows(rows, tasks, screen, scrollPaneIn);

  return {
    early,
    screen: {
      ref: screen,
      onFocus: (event: FocusEvent) => {
        left.onFocus(event);
        const isFromElsewhere = screen.current?.contains(event.relatedTarget) !== true;
        if (isFromElsewhere && event.target.matches(".bz-scroll-pane")) enter();
      },
      onBlur: left.onBlur,
    },
  };
}
