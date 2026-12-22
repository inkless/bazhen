import { type FocusEvent, type KeyboardEvent, useEffect, useRef, useState } from "react";
import { type FleetLine, ended } from "./line.ts";

const LINES = ".agent-line-open";

/** The id of the agent whose line `element` is in. */
const agentOf = (element: Element) =>
  element.closest("[data-agent]")?.getAttribute("data-agent") ?? undefined;

/** Where each key takes focus from line `at` of `count`; going round from either end. */
const MOVES: Readonly<Record<string, (at: number, count: number) => number>> = {
  j: (at, count) => (at + 1) % count,
  ArrowDown: (at, count) => (at + 1) % count,
  k: (at, count) => (at - 1 + count) % count,
  ArrowUp: (at, count) => (at - 1 + count) % count,
  Home: () => 0,
  End: (_, count) => count - 1,
};

/**
 * The keys of a list of agents, `lines` in the order drawn. The list is one tab stop: the line last
 * focused since another agent was opened, else the `current` one, else the first. F2 renames a live
 * agent in its line's place. A key with a modifier, or pressed off a line, as in the rename field,
 * is left alone.
 */
export function useLineKeys(
  lines: readonly Pick<FleetLine, "id" | "state">[],
  current: string | undefined,
) {
  const list = useRef<HTMLElement>(null);
  const [focused, setFocused] = useState<string | undefined>(undefined);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [opened, setOpened] = useState(current);
  if (opened !== current) {
    setOpened(current);
    setFocused(undefined);
  }
  const listed = (id: string | undefined) => lines.some((line) => line.id === id);
  const stop = [focused, current].find(listed) ?? lines[0]?.id;

  const refocus = useRef<string | null>(null);
  useEffect(() => {
    if (renaming !== null || refocus.current === null) return;
    const id = refocus.current;
    refocus.current = null;
    const all = list.current?.querySelectorAll<HTMLElement>(LINES) ?? [];
    [...all].find((line) => agentOf(line) === id)?.focus();
  }, [renaming]);

  return {
    list,
    stop,
    /** Puts focus on the tab stop, leaving the list scrolled as it is. */
    focusStop: () => {
      const line = list.current?.querySelector<HTMLElement>(`${LINES}[tabindex="0"]`);
      line?.focus({ preventScroll: true });
    },
    renaming,
    /** Closes the rename field, giving focus back to the line if the field still had it. */
    onRenamed: () => {
      const held = document.activeElement?.closest("form") ?? null;
      if (held !== null && list.current?.contains(held) === true) refocus.current = renaming;
      setRenaming(null);
    },
    onFocus: (event: FocusEvent) => {
      if (event.target.matches(LINES)) setFocused(agentOf(event.target));
    },
    onKeyDown: (event: KeyboardEvent) => {
      const { target, key } = event;
      if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
      if (!(target instanceof HTMLElement) || !target.matches(LINES)) return;
      if (key === "F2") {
        const line = lines.find(({ id }) => id === agentOf(target));
        if (line === undefined || ended(line.state)) return;
        event.preventDefault();
        setRenaming(line.id);
        return;
      }
      const move = MOVES[key];
      if (move === undefined) return;
      event.preventDefault();
      const all = [...(list.current?.querySelectorAll<HTMLElement>(LINES) ?? [])];
      all[move(all.indexOf(target), all.length)]?.focus();
    },
  };
}
