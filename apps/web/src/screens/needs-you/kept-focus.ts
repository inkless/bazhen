import { type FocusEvent, useCallback, useLayoutEffect, useRef } from "react";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import { useMove } from "../../shell/router.tsx";
import { lastPress } from "../../shell/terminal-focus.ts";
import type { NamedTask } from "../../subjects/tasks.ts";
import { beginOn } from "./cursor.ts";
import type { DrawnRow } from "./drawn-rows.ts";
import { isWindowLeft, useLeftFocus } from "./left-focus.ts";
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
  /** Whether somebody at the keys has come to the pane, and is to go on once there is a row. */
  const isComing = useRef(false);
  /** What has focus back as the window does, while the person is away from it. */
  const away = useRef<EventTarget>(null);
  const move = useMove();
  const moved = useRef(move);

  /**
   * Goes on from the pane to where the first row begins, at once or as it comes, for a person at the
   * keys: after a click or a tap the cursor would mark an answer as if it were picked. On a page just
   * loaded nothing was pressed yet, and only where there is a mouse is there surely a keyboard.
   */
  const enter = useCallback(() => {
    const first = screen.current?.querySelector<HTMLElement>("[data-need]");
    const last = lastPress();
    const isAtKeys = last === "key" || (last === null && hasMouse());
    isComing.current = isAtKeys && !first;
    if (isAtKeys && first) beginOn(first);
  }, []);

  useLayoutEffect(() => {
    if (rows === undefined || screen.current === null) return;
    const isAsked = moved.current !== move;
    moved.current = move;
    // Asked for again, as by its key, the screen may have focus on the pane already.
    const isOnPane = document.activeElement === scrollPaneIn(screen.current);
    if (isOnPane && (isAsked || isComing.current)) enter();
  }, [rows, move, enter]);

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
        // Focus back with the window is no coming to the pane, whatever key the person left by.
        const isBack = away.current === event.target;
        away.current = null;
        if (!isBack && event.target.matches(".bz-scroll-pane")) enter();
      },
      onBlur: (event: FocusEvent) => {
        left.onBlur(event);
        away.current = isWindowLeft(event) ? event.target : null;
      },
    },
  };
}
