import type { StreamEnv } from "../client/terminal-stream.ts";

/**
 * How long focus must stay in a terminal before it is taken over. A click that brings a window back
 * gives focus before its press, which may start a drag; and going through agents with the keys
 * passes each on the way.
 */
export const FOCUS_SETTLES_MS = 250;
/** How long after a click another makes it a double click, on most systems. */
export const CLICK_SETTLES_MS = 500;

let isGivenBack = false;

/**
 * Puts focus back in `input`, which had it before something of the app's own took it for a moment.
 * The person didn't turn to it anew, so where it is a terminal's it takes that from no other view.
 * The page must have the keyboard by now, or the browser tells of the focus only once it has.
 */
export function giveFocusBack(input: HTMLElement): void {
  isGivenBack = true;
  input.focus({ preventScroll: true });
  isGivenBack = false;
}

/** What is asked of the terminal, and done to it. */
interface Taken {
  /** Whether the keys typed now go to it. */
  readonly holdsFocus: () => boolean;
  readonly hasSelection: () => boolean;
  /** Runs `step` once the output that has come is drawn. */
  readonly inTurn: (step: () => void) => void;
  readonly take: () => void;
}

export interface Taking {
  /**
   * Whether the view is attached. A take that comes due before it first is waits for that, however
   * many tries it needs. One from before a later loss, or during it, never comes: another view may
   * have taken the terminal since.
   */
  attached(now: boolean): void;
  /** Counts a click the terminal's program was kept from, whichever button it was. */
  clicked(): void;
  /** Gives up a take still to come: a key took it already, or the terminal left the page. */
  drop(): void;
  detach(): void;
}

/**
 * Takes a terminal over once a person has put focus in it, or clicked in it, and is still: its size
 * changes with it, which would move the text under a drag and clear a selection. Nothing else does,
 * so of two windows each keeps what it took until a person turns to the other.
 */
export function takeOnFocus(
  host: HTMLElement,
  input: HTMLElement,
  env: Pick<StreamEnv, "setTimeout" | "clearTimeout" | "visible" | "onVisibility">,
  { holdsFocus, hasSelection, inTurn, take }: Taken,
): Taking {
  let link: "opening" | "attached" | "lost" = "opening";
  /** The button that is down since a press in the terminal. */
  let pressed: number | null = null;
  /** Whether focus has left since that press. */
  let wentAway = false;
  /** Whether the press is a click that takes, if it selects nothing. */
  let clicks = false;
  /** Whether the take to come is of a click the program was kept from. */
  let wasKept = false;
  let settling: number | null = null;
  let isDue = false;

  const drop = () => {
    if (settling !== null) env.clearTimeout(settling);
    settling = null;
    isDue = clicks = wasKept = false;
  };
  const takeIfDue = () =>
    inTurn(() => {
      if (!isDue || link !== "attached") return;
      isDue = false;
      if (env.visible() && holdsFocus() && !hasSelection()) take();
    });
  const settle = (ms: number) => {
    drop();
    if (link === "lost") return;
    settling = env.setTimeout(() => {
      settling = null;
      isDue = true;
      takeIfDue();
    }, ms);
  };

  const focused = () => {
    if (pressed === null && !isGivenBack) settle(FOCUS_SETTLES_MS);
  };
  const left = () => {
    wentAway = pressed !== null;
    drop();
  };
  /** A menu ends a click it opened from, before the release or, on Windows, after it. */
  const menu = () => {
    if (!wasKept) drop();
  };
  const down = ({ button, target }: MouseEvent) => {
    drop();
    pressed = button;
    wentAway = false;
    clicks = button === 0 && !(target instanceof Element && target.closest(".scrollbar"));
  };
  const release = () => {
    pressed = null;
    if (clicks) settle(CLICK_SETTLES_MS);
    else if (wentAway) settle(FOCUS_SETTLES_MS);
  };
  const up = ({ button }: MouseEvent) => {
    if (button === pressed) release();
  };
  /** A release outside the window may never come, but the next move tells of it. */
  const moved = ({ buttons }: MouseEvent) => {
    if (pressed !== null && buttons === 0) release();
  };

  const listening = new AbortController();
  const how = { capture: true, signal: listening.signal };
  input.addEventListener("focus", focused, how);
  input.addEventListener("blur", left, how);
  // What is composed is typed, and takes it, once it is committed.
  input.addEventListener("compositionstart", drop, how);
  host.addEventListener("mousedown", down, how);
  host.addEventListener("contextmenu", menu, how);
  document.addEventListener("mouseup", up, how);
  document.addEventListener("mousemove", moved, how);
  const unwatch = env.onVisibility(focused);

  return {
    attached(now) {
      if (!now && link === "opening") return;
      link = now ? "attached" : "lost";
      if (now) takeIfDue();
      else drop();
    },
    clicked() {
      settle(CLICK_SETTLES_MS);
      wasKept = true;
    },
    drop,
    detach() {
      listening.abort();
      unwatch();
      drop();
    },
  };
}
