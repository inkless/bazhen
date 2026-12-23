import { type RefObject, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { SIZE_CLASS_FROM } from "../../shell/size.ts";

/** The least height, in px, of an agent's terminal and of its dock, each with all its parts. */
export type LeastHeights = {
  readonly agent: number;
  readonly dock: number;
  /** Where the dock is under 600px wide, so that its buttons take a second line. */
  readonly narrowDock: number;
};

/** Those `dock.css` gives `room`. */
function leastHeights(room: HTMLElement): LeastHeights {
  const style = getComputedStyle(room);
  const px = (name: string) => Number.parseFloat(style.getPropertyValue(name));
  return {
    agent: px("--agent-least"),
    dock: px("--dock-least"),
    narrowDock: px("--narrow-dock-least"),
  };
}

/**
 * Where an agent's shells fit in a room: in a dock wherever the person chose, only `beside` its
 * terminal, or, with no room for two terminals, as `tabs`.
 */
export type DockFit = "choice" | "beside" | "tabs";

/** The room past a layout's least that one with less must have to change to it. */
export const SPARE_PX = 16;

const ROOMIER: readonly DockFit[] = ["tabs", "beside", "choice"];

function fitIn(width: number, height: number, least: LeastHeights): DockFit {
  const wide = width >= SIZE_CLASS_FROM.medium;
  if (height >= least.agent + (wide ? least.dock : least.narrowDock)) return "choice";
  return wide && height >= least.narrowDock ? "beside" : "tabs";
}

/**
 * How shells that fitted as `before` fit in a room of `width` by `height`. One that grows changes
 * only with room to spare, so that a size near a layout's least doesn't change it back and forth.
 */
export function dockFit(
  { width, height }: { width: number; height: number },
  least: LeastHeights,
  before: DockFit | null,
): DockFit {
  // Not drawn, so not measured.
  if (width === 0) return before ?? "choice";
  const fit = fitIn(width, height, least);
  const rank = (one: DockFit) => ROOMIER.indexOf(one);
  if (before === null || rank(fit) <= rank(before)) return fit;
  const spared = fitIn(width - SPARE_PX, height - SPARE_PX, least);
  return rank(spared) > rank(before) ? spared : before;
}

/** Which terminal of the room someone types in, if they do. */
export type Typing = "agent" | "shell" | null;

/** How the room is laid out: as its shells fit, or with `only` the terminal typed in shown. */
export type RoomLayout = { readonly fit: DockFit; readonly only: Typing };

/**
 * The layout after `last`, for shells that now fit as `fit`. Changing to tabs or from them draws
 * the terminals anew, which takes focus and so the soft keyboard with it: while that is up, a room
 * for one terminal hides the other instead, and tabs stay tabs.
 */
export function nextLayout(
  last: RoomLayout | null,
  fit: DockFit,
  { keyboard, typing }: { keyboard: boolean; typing: Typing },
): RoomLayout {
  if (keyboard && last !== null && (last.fit === "tabs") !== (fit === "tabs")) {
    return last.fit === "tabs" ? last : { fit: last.fit, only: last.only ?? typing ?? "agent" };
  }
  return { fit, only: null };
}

const same = (a: RoomLayout | null, b: RoomLayout) => a?.fit === b.fit && a.only === b.only;

export type RoomEvents = {
  /** Which terminal is typed in now. */
  typing: () => Typing;
  /**
   * Called as the room changes to tabs or from them, before it is drawn so, with the shell its dock
   * showed before its shells were last tabs. Answers that shell, for the next change.
   */
  onSwap: (toTabs: boolean, typing: Typing, docked: string | null) => string | null;
  /** Called once it is drawn, if a terminal was typed in, for that one to take focus again. */
  onSwapped: (typing: Exclude<Typing, null>) => void;
};

/** An agent's room. */
export type Room = {
  readonly agentId: string;
  readonly element: RefObject<HTMLElement | null>;
  readonly compact: boolean;
};

type Left = {
  readonly agentId: string;
  readonly fit: DockFit;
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
 * How `room` is laid out, by the size it has, which a banner, a bar or the soft keyboard takes
 * from; a compact window's is always tabs. Null until it is measured, before the page is painted:
 * a terminal drawn sooner could be opened in one layout only to move to another.
 */
export function useRoomLayout(
  { agentId, element: ref, compact }: Room,
  { typing, onSwap, onSwapped }: RoomEvents,
): RoomLayout | null {
  const [layout, setLayout] = useState<RoomLayout | null>(null);
  const last = useRef<RoomLayout | null>(null);
  const docked = useRef<string | null>(null);
  const change = useEffectEvent((next: RoomLayout, before: DockFit | null, was: Typing) => {
    last.current = next;
    const toTabs = next.fit === "tabs";
    if (before !== null && (before === "tabs") !== toTabs) {
      docked.current = onSwap(toTabs, was, docked.current);
    }
    setLayout(next);
  });
  const start = useEffectEvent((element: HTMLElement) => {
    const from = left?.agentId === agentId ? left : null;
    if (from !== null) {
      // Two rooms may be drawn in its place, and only the first goes on from it.
      left = null;
      docked.current = from.docked;
    }
    const was = from?.typing ?? null;
    change({ fit: fitOf(element, compact, null), only: null }, from?.fit ?? null, was);
    // A tab's terminal is drawn a render after its tabs, and all of those come before this.
    if (was !== null) queueMicrotask(() => onSwapped(was));
  });
  const measure = useEffectEvent((element: HTMLElement) => {
    const before = last.current;
    const was = typing();
    const next = nextLayout(before, fitOf(element, compact, before?.fit ?? null), {
      keyboard: document.documentElement.hasAttribute("data-keyboard"),
      typing: was,
    });
    if (same(before, next)) return;
    if ((before?.fit === "tabs") === (next.fit === "tabs")) {
      change(next, before?.fit ?? null, was);
      return;
    }
    flushSync(() => change(next, before?.fit ?? null, was));
    if (was !== null) onSwapped(was);
  });
  const stop = useEffectEvent(() => {
    const fit = last.current?.fit;
    if (fit !== undefined) leave({ agentId, fit, typing: typing(), docked: docked.current });
  });
  useLayoutEffect(() => {
    const element = ref.current;
    if (element === null) return undefined;
    // The observer's first call comes too late: the page may have been painted empty by then.
    start(element);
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
  return layout;
}

const fitOf = (room: HTMLElement, compact: boolean, before: DockFit | null): DockFit =>
  compact
    ? "tabs"
    : dockFit({ width: room.clientWidth, height: room.clientHeight }, leastHeights(room), before);
