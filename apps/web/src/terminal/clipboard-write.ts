import type { IParser } from "@xterm/xterm";
import { type PendingCopy, copiesFromPress, openCopy } from "./pending-copy.ts";

/** The most bytes of text taken from one write: ten times the most Codex sends, and still quick to decode. */
export const MOST_COPIED_BYTES = 1_000_000;

/** How many characters of a text its notice shows. */
const BEGINNING = 60;

/** A copy that didn't reach the clipboard: its text, and whether a press of Copy may still do it. */
export type Uncopied = { readonly text: string; readonly canCopy: boolean } | "too long";

/** Puts a text in the device's clipboard, or one still to come, which it asks the browser for at once. */
export type Copy = (text: string | Promise<string>) => Promise<void>;

/**
 * The text of an OSC 52 write to the clipboard, or null where `data` is none: a question, a write
 * to X's other selections, or bytes that aren't text.
 */
export function writtenText(data: string): { readonly text: string } | "too long" | null {
  const [, to = "", encoded = ""] = /^([^;]*);([A-Za-z0-9+/]+={0,2})$/.exec(data) ?? [];
  if (encoded === "" || !(to === "" || to.includes("c"))) return null;
  const bytes = Math.floor((encoded.replace(/=+$/, "").length * 3) / 4);
  if (bytes > MOST_COPIED_BYTES) return "too long";
  try {
    const decoded = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
    return { text: new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(decoded) };
  } catch {
    return null;
  }
}

/** The beginning of `text` on one line, without the characters that would hide or reorder it. */
export function beginning(text: string): string {
  const whole = text.trimStart();
  // Cut first, as a text can be long.
  const start = whole.slice(0, BEGINNING * 8);
  const line = start.replace(/[\s\p{C}]+/gu, " ").trim();
  const shown = Array.from(line).slice(0, BEGINNING).join("");
  return shown === line && start.length === whole.length ? shown : `${shown}…`;
}

interface Writes {
  /** Copies the text last said not to have been, for a press of Copy. */
  readonly again: () => void;
  readonly release: () => void;
}

interface Page {
  /** Whether a write read now may be this person's: the view drives, has focus, and is live. */
  readonly mayTake: () => boolean;
  /** Whether the program has the mouse, so that a drag is its own to copy from. */
  readonly hasMouse: () => boolean;
  /** Puts a text in the device's clipboard; null where the page has none. */
  readonly copy: () => Copy | null;
  /** Says what copy didn't reach the clipboard, or that there is none to say any more. */
  readonly uncopied: (now: Uncopied | null) => void;
}

/**
 * Puts what a program writes to the clipboard (OSC 52) in the device's, once for each key or press
 * in `host`. The clipboard is never read: a program that asks what it holds gets no answer.
 */
export function takeWrites(
  host: HTMLElement,
  parser: Pick<IParser, "registerOscHandler">,
  { mayTake, hasMouse, copy, uncopied }: Page,
): Writes {
  let pressed = false;
  /** Counts presses and writes, so that a refusal that comes after the next is dropped. */
  let turn = 0;
  let told: Uncopied | null = null;
  let pending: PendingCopy | null = null;
  const dropPending = () => {
    pending?.drop();
    pending = null;
  };
  const tell = (now: Uncopied | null) => {
    if (now === null && told === null) return;
    told = now;
    uncopied(now);
  };
  const take = (text: string) => {
    const mine = ++turn;
    const refused = () => {
      if (mine === turn) tell({ text, canCopy: true });
    };
    const given = pending?.give(text) ?? null;
    if (given !== null) return void given.catch(refused);
    dropPending();
    const put = copy();
    if (put === null) return tell({ text, canCopy: false });
    // The desktop app would let a write through long after any press.
    if (!(navigator.userActivation?.isActive ?? true)) return tell({ text, canCopy: true });
    tell(null);
    put(text).catch(refused);
  };
  parser.registerOscHandler(52, (data) => {
    if (!pressed || !mayTake()) return true;
    const written = writtenText(data);
    if (written === null) return true;
    pressed = false;
    if (written === "too long") {
      turn += 1;
      dropPending();
      tell(written);
    } else take(written.text);
    return true;
  });

  const listening = new AbortController();
  const on = { capture: true, signal: listening.signal };
  const press = () => {
    pressed = true;
    turn += 1;
    dropPending();
    tell(null);
  };
  host.addEventListener("keydown", press, on);
  host.addEventListener(
    "pointerdown",
    ({ pointerType }) => {
      press();
      if (pointerType !== "mouse" || !hasMouse() || !copiesFromPress(navigator.vendor)) return;
      const put = copy();
      if (put !== null) pending = openCopy(put);
    },
    on,
  );
  host.addEventListener(
    "focusout",
    () => {
      pressed = false;
      dropPending();
    },
    on,
  );
  return {
    again() {
      const put = copy();
      if (put === null || told === null || told === "too long") return;
      const { text } = told;
      const mine = ++turn;
      put(text).then(
        () => mine === turn && tell(null),
        () => mine === turn && tell({ text, canCopy: false }),
      );
    },
    release() {
      listening.abort();
      dropPending();
    },
  };
}
