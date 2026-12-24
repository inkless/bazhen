import { SLOP_PX } from "@bazhen/web-ui/pan-guard.ts";

/** How long a finger rests before it is a long press, as phones have it. */
export const HOLD_MS = 500;
/** How long after a finger lifts the browser's mouse events for it may still come. */
export const AFTER_LIFT_MS = 700;

export interface HoldToPaste {
  /** Whether the device is one with a long press: until then nothing here is on the page. */
  want(on: boolean): void;
  /** Whether the view is at the newest output, where the cursor's line is on the screen. */
  following(now: boolean): void;
  detach(): void;
}

/**
 * Lays xterm.js's input, which is otherwise out of sight, over the cursor's line, so that a long
 * press there opens the phone's own menu with Paste in it (`[data-holds-paste]` in `terminal.css`).
 * A tap there still clicks where it was; of a long press the program gets nothing. `toCursor` puts
 * the input back on the cursor.
 */
export function holdToPaste(
  host: HTMLElement,
  input: HTMLTextAreaElement,
  toCursor: () => void,
): HoldToPaste {
  let listening: AbortController | null = null;
  let isLive = true;
  let isComposing = false;
  /** When the finger now on the line came down. */
  let downAt: number | null = null;
  let keptUntil = 0;
  /** Where that finger came down, until it has gone too far to be resting. */
  let restsAt: { x: number; y: number } | null = null;

  const start = (event: TouchEvent) => {
    keptUntil = 0;
    const touch = event.target === input && event.touches.length === 1 ? event.touches[0] : null;
    downAt = touch ? event.timeStamp : null;
    restsAt = touch ? { x: touch.clientX, y: touch.clientY } : null;
    // The phone would select a word of what was typed before, which isn't seen.
    if (downAt !== null && !isComposing) input.value = "";
  };
  // No finger is quite still, and a phone may drop its long press once a swipe prevents a move.
  const move = (event: TouchEvent) => {
    const touch = event.touches[0];
    if (restsAt === null || touch === undefined) return;
    const { x, y } = restsAt;
    const gone = Math.max(Math.abs(touch.clientX - x), Math.abs(touch.clientY - y));
    if (gone < SLOP_PX) event.stopPropagation();
    else restsAt = null;
  };
  const end = (event: TouchEvent) => {
    restsAt = null;
    if (downAt === null) return;
    // A phone takes the touch away as it opens its menu.
    const isHold = event.type === "touchcancel" || event.timeStamp - downAt >= HOLD_MS;
    if (isHold) keptUntil = event.timeStamp + AFTER_LIFT_MS;
    downAt = null;
  };
  // Its default stays, which is the phone's menu.
  const keep = (event: Event) => {
    if (downAt !== null || event.timeStamp < keptUntil) event.stopImmediatePropagation();
  };

  const listen = (signal: AbortSignal) => {
    const how = { capture: true, passive: true, signal };
    host.addEventListener("touchstart", start, how);
    host.addEventListener("touchmove", move, how);
    host.addEventListener("touchend", end, how);
    host.addEventListener("touchcancel", end, how);
    for (const type of ["mousemove", "mousedown", "mouseup", "click", "contextmenu"]) {
      host.addEventListener(type, keep, how);
    }
    // xterm.js has just moved the input under the finger or the mouse, where the browser looks for
    // it as it opens the menu, so it goes back only after that.
    const replace = () =>
      setTimeout(() => {
        if (!signal.aborted) toCursor();
      });
    host.addEventListener("contextmenu", replace, { signal });
    const compose = () => {
      isComposing = true;
      // A keyboard shows its choices at the caret, which would be at the line's start.
      input.style.textIndent = input.style.left;
    };
    const composed = () => {
      isComposing = false;
      input.style.textIndent = "";
    };
    input.addEventListener("compositionstart", compose, how);
    input.addEventListener("compositionend", composed, how);
  };
  const lay = () => host.toggleAttribute("data-holds-paste", listening !== null && isLive);
  const want = (on: boolean) => {
    if (on === (listening !== null)) return;
    listening?.abort();
    listening = on ? new AbortController() : null;
    if (listening !== null) listen(listening.signal);
    downAt = null;
    restsAt = null;
    keptUntil = 0;
    input.style.textIndent = "";
    isComposing = false;
    lay();
  };
  return {
    want,
    following(now) {
      isLive = now;
      lay();
    },
    detach: () => want(false),
  };
}
