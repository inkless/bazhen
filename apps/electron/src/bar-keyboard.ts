import type { Input } from "electron";

/** What can have the keyboard: a page, or the bar over it. */
export interface Holder {
  /** Whether it has it now, which it hasn't while it is hidden or its window isn't in front. */
  isFocused(): boolean;
  focus(): void;
}

type Press = Pick<Input, "type" | "code" | "isAutoRepeat">;

/**
 * Who has the keyboard, `page` or the bar that finds words in it, and which keys are the bar's until
 * they are let go. All else that turns on it asks here. `left` hears that the person went from the
 * page to an open bar.
 */
export function barKeyboard(page: Holder, left: () => void) {
  /** The bar, while it is open. */
  let bar: Holder | null = null;
  /** Whether the open bar had it last. The person may be in another program since. */
  let isBars = false;
  /** The keys down whose first press the bar took, by where they sit. */
  const held = new Set<string>();

  return {
    /** Whether the person is in the page or its bar now. */
    isHere: () => page.isFocused() || bar?.isFocused() === true,
    isBars: () => isBars,
    /** Gives it to `to`, the bar, which is open from now on. */
    open(to: Holder) {
      bar = to;
      isBars = true;
      to.focus();
    },
    /**
     * The bar closes: the page gets the keyboard, but not from another program. Answers whether it
     * was the bar's.
     */
    close(): boolean {
      const [had, isNow] = [isBars, bar?.isFocused() === true];
      bar = null;
      isBars = false;
      if (isNow) page.focus();
      return had;
    },
    /** Gives it to the one that had it last, as the person comes back to the window. */
    focus: () => (isBars && bar !== null ? bar : page).focus(),
    /** Chromium gave it to the page. */
    cameToPage() {
      isBars = false;
    },
    /** Chromium gave it to the bar, by a press there too. */
    cameToBar() {
      if (bar === null) return;
      if (!isBars) left();
      isBars = true;
    },
    /** The bar took `press`, and has that key until it is let go. */
    takes({ type, code }: Press) {
      if (type === "keyDown") held.add(code);
      else held.delete(code);
    },
    /**
     * Whether `press`, which came to the page, is of a key the bar has: a held Escape closes the bar,
     * and would then go on in a terminal.
     */
    keeps({ type, code, isAutoRepeat }: Press): boolean {
      if (!held.has(code)) return false;
      // Pressed anew: it was let go where neither saw it.
      const isNew = type === "keyDown" && !isAutoRepeat;
      if (type === "keyUp" || isNew) held.delete(code);
      return !isNew;
    },
  };
}
