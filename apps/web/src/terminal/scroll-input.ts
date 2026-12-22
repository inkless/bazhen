import type { Terminal } from "@xterm/xterm";
import { ScrollSteps } from "./scroll-steps.ts";
import type { WheelAction } from "./wheel.ts";

const encoder = new TextEncoder();
const ARROWS = {
  normal: { up: encoder.encode("\x1b[A"), down: encoder.encode("\x1b[B") },
  application: { up: encoder.encode("\x1bOA"), down: encoder.encode("\x1bOB") },
};

/** Pixels per unit of a wheel event's delta, by its `deltaMode`: pixels, lines or pages. */
function pixelsPerUnit(mode: number, row: number, rows: number): number {
  if (mode === WheelEvent.DOM_DELTA_PAGE) return row * rows;
  return mode === WheelEvent.DOM_DELTA_LINE ? row : 1;
}

/**
 * Routes the wheel and a trackpad on `element` by `route()`, sending arrow keys through `input`.
 * Returns its undoing.
 */
export function attachScrollInput(
  element: HTMLElement,
  term: Terminal,
  route: () => WheelAction,
  input: (bytes: Uint8Array<ArrayBuffer>) => void,
): () => void {
  const screen = element.querySelector<HTMLElement>(".xterm-screen") ?? element;
  const steps = new ScrollSteps();
  // Caught before xterm.js sees it: on the alternate screen it would send arrow keys as typed
  // input, taking the lease.
  const wheel = (event: WheelEvent) => {
    const action = route();
    if (action === "app" || action === "local") return;
    event.preventDefault();
    event.stopPropagation();
    if (action === "swallow") return;
    const row = Math.max(1, screen.getBoundingClientRect().height / term.rows);
    const rows = steps.add(-event.deltaY * pixelsPerUnit(event.deltaMode, row, term.rows), row);
    const keys = term.modes.applicationCursorKeysMode ? ARROWS.application : ARROWS.normal;
    for (let i = 0; i < Math.abs(rows); i++) input(rows > 0 ? keys.up : keys.down);
  };
  element.addEventListener("wheel", wheel, { capture: true, passive: false });
  return () => element.removeEventListener("wheel", wheel, { capture: true });
}
