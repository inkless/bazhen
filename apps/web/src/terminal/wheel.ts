export type TerminalKind = "agent" | "shell";

/** The mouse reports a program asked for, as xterm.js names them. */
export type MouseTracking = "none" | "x10" | "vt200" | "drag" | "any";

export interface WheelContext {
  readonly mouseTracking: MouseTracking;
  /** The program is on its alternate screen (`onAlternateScreen`). */
  readonly alternate: boolean;
  readonly kind: TerminalKind;
}

/**
 * - `app`: xterm.js sends the wheel to the program as mouse reports.
 * - `local`: the browser scrolls its own scrollback; nothing is sent.
 * - `arrows`: Up and Down keys, the "alternate scroll" of ordinary terminals, for `less` and `man`.
 * - `swallow`: nothing happens. An agent's TUI on its alternate screen takes arrows as
 *   prompt-history recall, so it never gets them.
 */
export type WheelAction = "app" | "local" | "arrows" | "swallow";

/** Where the wheel, a trackpad or a swipe goes. */
export function wheelAction({ mouseTracking, alternate, kind }: WheelContext): WheelAction {
  // X10's reports are of presses alone: xterm.js would send an arrow key for the wheel.
  if (mouseTracking !== "none" && mouseTracking !== "x10") return "app";
  if (!alternate) return "local";
  return kind === "shell" ? "arrows" : "swallow";
}

/** A view's terminal, as far as which of its buffers is active. */
export interface BufferTarget {
  readonly buffer: { readonly active: { readonly type: "normal" | "alternate" } };
}

/**
 * Whether the program is on its alternate screen, as of the bytes the view has parsed: they carry
 * the switch.
 */
export const onAlternateScreen = (term: BufferTarget): boolean =>
  term.buffer.active.type === "alternate";
