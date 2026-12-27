import { type RefObject, useEffectEvent, useLayoutEffect, useRef, useState } from "react";

/** The least height, in px, of an agent's terminal and of the dock under it, each with all its parts. */
export type LeastHeights = { readonly agent: number; readonly dock: number };

/** Those `dock.css` gives `room`. */
export function leastHeights(room: HTMLElement): LeastHeights {
  const style = getComputedStyle(room);
  const px = (name: string) => Number.parseFloat(style.getPropertyValue(name));
  return { agent: px("--agent-least"), dock: px("--dock-least") };
}

/** The height past the least that a room with less must have to take a dock again. */
export const SPARE_PX = 16;

/**
 * Whether a room of `height` has room for a dock under its agent's terminal, given whether it had.
 * One that grows takes it only with height to spare, so that a height near the least doesn't open
 * and close it over and over.
 */
export function hasHeight(
  height: number,
  { agent, dock }: LeastHeights,
  had: boolean | null,
): boolean {
  return height >= agent + dock + (had === false ? SPARE_PX : 0);
}

/** Which terminal of the room someone types in, if they do. */
export type Typing = "agent" | "shell" | null;

/** Whether a dock fits under the agent's terminal, or with `only` the one typed in shown. */
export type DockFit = { readonly hasHeight: boolean; readonly only: Typing };

/**
 * The fit after `last`, of a room that has the height for both now, or hasn't. While the soft
 * keyboard takes it, the terminal typed in shows alone: another change would take focus, and so the
 * keyboard, with it.
 */
export function nextFit(
  last: DockFit | null,
  has: boolean,
  { keyboard, typing }: { keyboard: boolean; typing: Typing },
): DockFit {
  if (keyboard && !has && last?.hasHeight === true) {
    return { hasHeight: true, only: last.only ?? typing ?? "agent" };
  }
  return { hasHeight: has, only: null };
}

const same = (a: DockFit | null, b: DockFit) => a?.hasHeight === b.hasHeight && a.only === b.only;

export type RoomEvents = {
  /** Which terminal is typed in now. */
  typing: () => Typing;
  /**
   * Called as a room takes the place of one of the other kind, with tabs in place of a dock or the
   * other way round, before it is drawn, with the shell the dock showed before its shells were last
   * tabs. Answers that shell, for the next change.
   */
  onSwap: (toTabs: boolean, typing: Typing, docked: string | null) => string | null;
  /** Called once it is drawn, if a terminal was typed in, for that one to take focus again. */
  onSwapped: (typing: Exclude<Typing, null>) => void;
};

/** An agent's room. */
export type Room = {
  readonly agentId: string;
  readonly element: RefObject<HTMLElement | null>;
  /** Whether its shells are tabs, as in a compact window. */
  readonly compact: boolean;
};

type Left = {
  readonly agentId: string;
  readonly compact: boolean;
  readonly typing: Typing;
  readonly docked: string | null;
};

/**
 * The room just taken off the page, for one drawn in its place to go on from. The shell draws the
 * screen anew as the window becomes compact or stops being so, in one commit: none later sees it.
 */
let left: Left | null = null;

function leave(room: Left) {
  left = room;
  queueMicrotask(() => {
    left = null;
  });
}

/**
 * How a dock fits in `room`, by the height it has, which a banner, a bar or the soft keyboard takes
 * from. Null until it is measured, before the page is painted: a terminal drawn sooner could be
 * opened at one size only to get another.
 */
export function useDockFit(
  { agentId, element: ref, compact }: Room,
  { typing, onSwap, onSwapped }: RoomEvents,
): DockFit | null {
  const [fit, setFit] = useState<DockFit | null>(null);
  const last = useRef<DockFit | null>(null);
  const docked = useRef<string | null>(null);
  const start = useEffectEvent(() => {
    const from = left?.agentId === agentId ? left : null;
    if (from === null) return;
    // Two rooms may be drawn in its place, and only the first goes on from it.
    left = null;
    docked.current = from.docked;
    const was = from.typing;
    if (from.compact !== compact) docked.current = onSwap(compact, was, docked.current);
    // A tab's terminal is drawn a render after its tabs, and all of those come before this.
    if (was !== null) queueMicrotask(() => onSwapped(was));
  });
  const measure = useEffectEvent((element: HTMLElement) => {
    const before = last.current;
    const had = before?.hasHeight ?? null;
    // One with no width isn't drawn, so not measured.
    const has =
      compact || element.clientWidth === 0
        ? (had ?? true)
        : hasHeight(element.clientHeight, leastHeights(element), had);
    const next = nextFit(before, has, {
      keyboard: document.documentElement.hasAttribute("data-keyboard"),
      typing: typing(),
    });
    if (same(before, next)) return;
    last.current = next;
    setFit(next);
  });
  const stop = useEffectEvent(() =>
    leave({ agentId, compact, typing: typing(), docked: docked.current }),
  );
  useLayoutEffect(() => {
    const element = ref.current;
    if (element === null) return undefined;
    start();
    // The observer's first call comes too late: the page may have been painted empty by then.
    measure(element);
    const observer = new ResizeObserver(() => measure(element));
    observer.observe(element);
    // A tablet's keyboard, attached or taken off, changes the least heights and not the room's.
    const bar = new MutationObserver(() => measure(element));
    bar.observe(element, { attributeFilter: ["data-key-bar"] });
    return () => {
      observer.disconnect();
      bar.disconnect();
      stop();
    };
  }, [ref]);
  return fit;
}
