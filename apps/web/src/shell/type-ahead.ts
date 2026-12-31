import { isPasteKey, keyText } from "../terminal/key-text.ts";
import { pastedText } from "../terminal/pasted-text.ts";
import { type TypedEarly, giveTyped, keepTyped } from "../terminal/typed-early.ts";
import { placeAt } from "./routes.ts";

/** How long a shell may take to get focus before the keys go where focus is again. */
const FOCUSED_WITHIN_MS = 10_000;

const MODIFIERS: ReadonlySet<string> = new Set([
  "Shift",
  "Control",
  "Alt",
  "AltGraph",
  "Meta",
  "CapsLock",
]);

/** What is typed for the one shell a press opens, until that shell's terminal has focus. */
export interface TypeAhead {
  /** The shell it is for, once there is one. */
  readonly for: (id: string) => void;
  /** Drops it all, and lets keys go where focus is: the shell didn't open, or isn't gone to. */
  readonly stop: () => void;
}

interface Going extends TypeAhead {
  readonly typed: TypedEarly;
  /** The keys down as it began, whose repeats are of that press. */
  readonly held: Set<string>;
  readonly id: () => string | null;
  /** A key last left to the app: one it had no use for comes back. */
  left: KeyboardEvent | null;
  /** Ends it, leaving what was typed to whoever has it. */
  readonly end: () => void;
}

let going: Going | null = null;

/**
 * Keeps what is typed from this press on for the shell it opens, and from everything else: focus
 * may be in an agent's terminal still, which an Enter meant for the shell would answer. Another
 * press that opens a shell ends it, as a person's going elsewhere does. `down` are the keys down.
 */
export function typeAhead(down: Iterable<string>): TypeAhead {
  going?.stop();
  let id: string | null = null;
  const place = placeAt(window.location.pathname);
  const ending = new AbortController();
  const typed = keepTyped({
    setTimeout: (run, ms) => window.setTimeout(run, ms),
    clearTimeout: (timer) => window.clearTimeout(timer),
  });
  const mine: Going = {
    typed,
    held: new Set(down),
    left: null,
    id: () => id,
    for(opened) {
      id = opened;
    },
    end() {
      ending.abort();
      if (going === mine) going = null;
    },
    stop() {
      typed.drop();
      mine.end();
    },
  };
  const moved = () => {
    const now = placeAt(window.location.pathname);
    if (now !== place && (id === null || now !== `/shells/${id}`)) mine.stop();
  };
  window.addEventListener("popstate", moved, { signal: ending.signal });
  const late = window.setTimeout(mine.stop, FOCUSED_WITHIN_MS);
  ending.signal.addEventListener("abort", () => window.clearTimeout(late));
  going = mine;
  return mine;
}

/** Ends what is kept: the person has gone on to something else. */
export const stopTypeAhead = (): void => going?.stop();

/** Gives the terminal of `input`, which has focus now, what was typed for it, and no other. */
export function landTypeAhead(input: HTMLElement): void {
  if (going === null) return;
  const { typed, id, end, stop } = going;
  const host = input.closest<HTMLElement>(".terminal-host");
  if (id() === null || host?.dataset["terminalId"] !== id()) return stop();
  end();
  giveTyped(input, typed);
}

function swallow(event: Event): true {
  event.preventDefault();
  event.stopImmediatePropagation();
  return true;
}

/** A letter with Ctrl may be one of the app's keys, which are taken first. */
const mayBeApps = (event: KeyboardEvent, text: string | null) =>
  text !== null && event.ctrlKey && !event.getModifierState("AltGraph");

/**
 * Whether a key pressed now is part of what is typed for a shell, and so no sign that the person
 * has gone on to something else. Called before anything else has the key.
 */
export function keepsKey(event: KeyboardEvent): boolean {
  if (going?.left) going.stop();
  if (going === null) return false;
  const { typed, held } = going;
  if (!event.repeat) held.delete(event.code);
  if (held.has(event.code)) return swallow(event);
  if (MODIFIERS.has(event.key) || isPasteKey(event)) return true;
  // What an input method makes of its keys is known only where they are typed.
  if (event.isComposing || event.keyCode === 229 || event.key === "Dead") {
    typed.drop(true);
    return swallow(event);
  }
  const text = keyText(event);
  if (mayBeApps(event, text)) {
    going.left = event;
    return true;
  }
  // Alone it moves focus on the page.
  if (text === null || (event.key === "Tab" && typed.isEmpty())) return false;
  typed.keep({ text });
  return swallow(event);
}

/** Keeps a letter typed with Ctrl that the app had no use for. */
export function keepsCtrlKey(event: KeyboardEvent): void {
  const text = keyText(event);
  if (going === null || text === null || !mayBeApps(event, text)) return;
  going.left = null;
  going.typed.keep({ text });
  swallow(event);
}

/** Keeps a paste, and anything else typed from where focus is still. */
function keepsInput(event: Event): void {
  if (going === null) return;
  if (event instanceof ClipboardEvent) {
    going.typed.keep({ text: pastedText(event), isPaste: true });
  }
  swallow(event);
}

/** Lets a key held as a shell was asked for be typed for it once it has been let go. */
export const letGo = (code: string): void => void going?.held.delete(code);

/** Listens for all that types but keydowns, which `keepsKey` is told of, until `signal` aborts. */
export function followTyping(signal: AbortSignal): void {
  for (const type of [
    "keypress",
    "beforeinput",
    "input",
    "compositionstart",
    "compositionupdate",
    "compositionend",
    "paste",
  ]) {
    window.addEventListener(type, keepsInput, { capture: true, signal });
  }
}
