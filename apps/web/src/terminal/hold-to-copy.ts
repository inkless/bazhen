import { SLOP_PX } from "@bazhen/web-ui/pan-guard.ts";
import type { Cell } from "./buffer-text.ts";
import { AFTER_LIFT_MS, HOLD_MS } from "./hold-to-paste.ts";
import { EDGE_PX } from "./sight.ts";

/** A place on the page, as a touch gives it. */
export interface Point {
  readonly clientX: number;
  readonly clientY: number;
}

export interface HoldToCopy {
  /** Whether the device is one with a long press: until then nothing here is on the page. */
  want(on: boolean): void;
  detach(): void;
}

interface HoldToCopyOptions {
  /** Whether a swipe glides on, which a finger that comes down stops. */
  readonly isGliding: () => boolean;
  /** A finger has rested at `point`. Answers whether there is text to show for it. */
  readonly held: (point: Point) => boolean;
}

/**
 * Tells of a long press on the terminal, but for one on `input`, which a phone answers with Paste
 * (hold-to-paste.ts). From then until its finger lifts the terminal hears nothing of it: it is no
 * swipe, and no tap, which would focus the terminal and open the keyboard.
 */
export function holdToCopy(
  host: HTMLElement,
  input: HTMLElement,
  { isGliding, held }: HoldToCopyOptions,
): HoldToCopy {
  let listening: AbortController | null = null;
  /** The finger that rests, until it has rested long enough or has gone too far. */
  let resting: { readonly at: Point; readonly timer: ReturnType<typeof setTimeout> } | null = null;
  /** Whether the finger that is down has been told of. */
  let isHeld = false;
  let keptUntil = 0;

  const forget = () => {
    if (resting !== null) clearTimeout(resting.timer);
    resting = null;
  };
  const tell = () => {
    if (resting === null) return;
    const { at } = resting;
    forget();
    isHeld = held(at);
  };
  const start = (event: TouchEvent) => {
    forget();
    // Another finger beside the one that is held.
    if (isHeld && event.touches.length > 1) return event.stopPropagation();
    isHeld = false;
    keptUntil = 0;
    const touch = event.touches[0];
    const on = event.target instanceof Element ? event.target : null;
    if (touch === undefined || event.touches.length > 1 || on === input) return;
    if (on?.closest(".scrollbar") || isGliding()) return;
    const { clientX, clientY } = touch;
    resting = { at: { clientX, clientY }, timer: setTimeout(tell, HOLD_MS) };
  };
  const move = (event: TouchEvent) => {
    if (isHeld) {
      event.stopPropagation();
      if (event.cancelable) event.preventDefault();
      return;
    }
    const touch = event.touches[0];
    if (resting === null || touch === undefined) return;
    const { clientX, clientY } = resting.at;
    const gone = Math.max(Math.abs(touch.clientX - clientX), Math.abs(touch.clientY - clientY));
    if (gone >= SLOP_PX) forget();
  };
  const end = (event: TouchEvent) => {
    forget();
    if (!isHeld) return;
    event.stopPropagation();
    // Without it the browser makes a tap of it.
    if (event.cancelable) event.preventDefault();
    if (event.touches.length > 0) return;
    isHeld = false;
    keptUntil = event.timeStamp + AFTER_LIFT_MS;
  };
  const keep = (event: Event) => {
    // Android's own long press, which may come first.
    if (event.type === "contextmenu") tell();
    if (!isHeld && event.timeStamp >= keptUntil) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  };

  const listen = (signal: AbortSignal) => {
    const how = { capture: true, passive: false, signal };
    host.addEventListener("touchstart", start, { ...how, passive: true });
    host.addEventListener("touchmove", move, how);
    host.addEventListener("touchend", end, how);
    host.addEventListener("touchcancel", end, how);
    for (const type of ["mousemove", "mousedown", "mouseup", "click", "contextmenu"]) {
      host.addEventListener(type, keep, how);
    }
  };
  const want = (on: boolean) => {
    if (on === (listening !== null)) return;
    listening?.abort();
    listening = on ? new AbortController() : null;
    if (listening !== null) listen(listening.signal);
    forget();
    isHeld = false;
    keptUntil = 0;
  };
  return { want, detach: () => want(false) };
}

/**
 * The cell at `point` of a grid drawn in `box` whose first row is the buffer's row `top`: the
 * nearest one for a point on the edge around it, and null for one further off.
 */
export function cellAt(
  { clientX, clientY }: Point,
  box: Pick<DOMRect, "left" | "top" | "width" | "height">,
  { cols, rows, top }: { cols: number; rows: number; top: number },
): Cell | null {
  const [right, down] = [clientX - box.left, clientY - box.top];
  if (right < -EDGE_PX || right > box.width + EDGE_PX) return null;
  if (down < -EDGE_PX || down > box.height + EDGE_PX) return null;
  return { x: cellOf(right, box.width, cols), y: top + cellOf(down, box.height, rows) };
}

/** Which of `count` cells, `size` px long together, is `at` px along them, or the nearest to it. */
const cellOf = (at: number, size: number, count: number) =>
  Math.max(0, Math.min(count - 1, Math.floor((at / size) * count)));
