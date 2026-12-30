import {
  type FocusEvent,
  type KeyboardEvent,
  type RefObject,
  useEffect,
  useRef,
  useState,
} from "react";
import { alone, ARROWS, rowAfter } from "../row-keys.ts";
import { type FleetLine, ended } from "./line.ts";

const LINES = ".agent-line-open";
/** What of a line can have focus: a screen reader may put it on the pin, which goes once pressed. */
const PARTS = `${LINES}, .pin-mark-unpin > button`;

/** The id of the agent whose line `element` is in. */
const agentOf = (element: Element) =>
  element.closest("[data-agent]")?.getAttribute("data-agent") ?? undefined;

/** Where `key` takes focus from line `at` of `count`: a step, or to an end by Home and End. */
function lineAfter(key: string, at: number, count: number): number | undefined {
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  return rowAfter(ARROWS, key, at, count);
}

/**
 * The keys of `list`, a list of agents, `lines` in the order drawn. The list is one tab stop: the line last
 * focused since another agent was opened, else the `current` one, else the first. F2 renames a live
 * agent in its line's place. A key with a modifier, or pressed off a line, as in the rename field,
 * is left alone.
 */
export function useLineKeys(
  list: RefObject<HTMLElement | null>,
  lines: readonly Pick<FleetLine, "id" | "state">[],
  current: string | undefined,
) {
  const [focused, setFocused] = useState<string | undefined>(undefined);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [opened, setOpened] = useState(current);
  if (opened !== current) {
    setOpened(current);
    setFocused(undefined);
  }
  const listed = (id: string | undefined) => lines.some((line) => line.id === id);
  const stop = [focused, current].find(listed) ?? lines[0]?.id;

  /** What has focus of a line, kept as it is taken away, which React tells of no blur for. */
  const lit = useRef<Element | null>(null);
  const refocus = useRef<string | null>(null);
  useEffect(() => {
    if (renaming !== null || refocus.current === null) return;
    const id = refocus.current;
    refocus.current = null;
    const all = list.current?.querySelectorAll<HTMLElement>(LINES) ?? [];
    [...all].find((line) => agentOf(line) === id)?.focus();
  }, [list, renaming]);

  return {
    stop,
    /** Puts focus on the tab stop, leaving the list scrolled as it is. */
    focusStop: () => {
      const line = list.current?.querySelector<HTMLElement>(`${LINES}[tabindex="0"]`);
      line?.focus({ preventScroll: true });
    },
    /** Whether this draw made the line with focus anew in another section, which took focus from it. */
    takeMoved: () => {
      const was = lit.current;
      if (was === null || was.isConnected) return false;
      lit.current = null;
      const id = agentOf(was);
      const all = list.current?.querySelectorAll(LINES) ?? [];
      return [...all].some((line) => agentOf(line) === id);
    },
    renaming,
    /** Closes the rename field, giving focus back to the line if the field still had it. */
    onRenamed: () => {
      const held = document.activeElement?.closest("form") ?? null;
      if (held !== null && list.current?.contains(held) === true) refocus.current = renaming;
      setRenaming(null);
    },
    onFocus: (event: FocusEvent) => {
      const isOnLine = event.target.matches(PARTS);
      lit.current = isOnLine ? event.target : null;
      if (isOnLine) setFocused(agentOf(event.target));
    },
    onBlur: () => {
      lit.current = null;
    },
    onKeyDown: (event: KeyboardEvent) => {
      const { target, key } = event;
      if (!alone(event)) return;
      if (!(target instanceof HTMLElement) || !target.matches(LINES)) return;
      if (key === "F2") {
        const line = lines.find(({ id }) => id === agentOf(target));
        if (line === undefined || ended(line.state)) return;
        event.preventDefault();
        setRenaming(line.id);
        return;
      }
      const all = [...(list.current?.querySelectorAll<HTMLElement>(LINES) ?? [])];
      const to = lineAfter(key, all.indexOf(target), all.length);
      if (to === undefined) return;
      event.preventDefault();
      all[to]?.focus();
    },
  };
}
