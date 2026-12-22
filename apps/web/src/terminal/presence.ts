import type { TerminalStream } from "../client/terminal-stream.ts";

/** What a program that asked for focus reports is sent as its terminal gets focus, and loses it. */
export const FOCUS_IN = "\x1b[I";
export const FOCUS_OUT = "\x1b[O";

export interface Presence {
  /** Sends a report, unless the view can't, and notes what it told the program of focus. */
  report(data: string, bytes?: Uint8Array<ArrayBuffer>): void;
  /** The terminal is on the page now, or is about to leave it. */
  shown(now: boolean): void;
  /** The stream is about to say that nobody can see the view. */
  hiding(): void;
}

/** Tells a terminal's stream whether it is on the page, and its program of focus lost by hiding. */
export function trackPresence(
  stream: () => Pick<TerminalStream, "report" | "show"> | null,
  /** Whether the program asked for focus reports. */
  asked: () => boolean,
  holdsFocus: () => boolean,
): Presence {
  const encoder = new TextEncoder();
  let onPage = true;
  /** Whether it had focus as it left the page, which took it away. */
  let leftWithFocus = false;
  /** Whether the last focus report that went out said the terminal has none. */
  let saidAway = false;

  const report = (data: string, bytes = encoder.encode(data)) => {
    if (stream()?.report(bytes) !== true) return;
    if (data === FOCUS_IN || data === FOCUS_OUT) saidAway = data === FOCUS_OUT;
  };
  return {
    report,
    shown(now) {
      onPage = now;
      if (now) {
        stream()?.show(true);
        return;
      }
      leftWithFocus = holdsFocus();
      // Said once this turn is over, as React may hide a terminal and show it again in one.
      queueMicrotask(() => stream()?.show(onPage));
    },
    // Not left to the blur, which may come once the view can't report it, or not at all.
    hiding() {
      const focused = onPage ? holdsFocus() : leftWithFocus;
      if (asked() && focused && !saidAway) report(FOCUS_OUT);
    },
  };
}
