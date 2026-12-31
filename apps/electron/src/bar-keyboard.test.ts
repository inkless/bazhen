import { describe, expect, it } from "vitest";
import { barKeyboard } from "./bar-keyboard.ts";

/** A page and its bar in a window, of which one has the keyboard or neither has. */
function open() {
  const is = { now: "page" as "page" | "bar" | null, left: 0 };
  const holder = (name: "page" | "bar") => ({
    isFocused: () => is.now === name,
    focus: () => void (is.now = name),
  });
  const keyboard = barKeyboard(holder("page"), () => (is.left += 1));
  return { is, keyboard, bar: holder("bar") };
}

describe("the keyboard of a page with a bar over it", () => {
  it("goes to the bar as it opens, and back to the page as it closes", () => {
    const { is, keyboard, bar } = open();
    keyboard.open(bar);
    const during = [is.now, keyboard.isBars()];
    const had = keyboard.close();
    expect([during, had, is.now, keyboard.isBars()]).toEqual([["bar", true], true, "page", false]);
  });

  it("is taken from no other program as the bar closes", () => {
    const { is, keyboard, bar } = open();
    keyboard.open(bar);
    is.now = null;
    expect([keyboard.close(), is.now]).toEqual([true, null]);
  });

  it("is here only while the page or its open bar has it", () => {
    const { is, keyboard, bar } = open();
    const inPage = keyboard.isHere();
    keyboard.open(bar);
    const inBar = keyboard.isHere();
    is.now = null;
    expect([inPage, inBar, keyboard.isHere()]).toEqual([true, true, false]);
  });

  it("goes back to the one that had it last, as the person comes back to the window", () => {
    const { is, keyboard, bar } = open();
    keyboard.open(bar);
    is.now = null;
    keyboard.focus();
    const first = is.now;
    keyboard.cameToPage();
    is.now = null;
    keyboard.focus();
    expect([first, is.now]).toEqual(["bar", "page"]);
  });

  it("tells that the person left the page for the bar, and not that they came back to the window", () => {
    const { is, keyboard, bar } = open();
    keyboard.open(bar);
    keyboard.cameToBar();
    const before = is.left;
    keyboard.cameToPage();
    keyboard.cameToBar();
    expect([before, is.left, keyboard.isBars()]).toEqual([0, 1, true]);
  });

  it("keeps a key the bar took from the page until it is let go", () => {
    const { keyboard } = open();
    const escape = { type: "keyDown", code: "Escape", isAutoRepeat: false } as const;
    const repeated = { ...escape, isAutoRepeat: true };
    keyboard.takes(escape);
    const kept = [repeated, repeated, { ...escape, type: "keyUp" } as const].map((press) =>
      keyboard.keeps(press),
    );
    expect([kept, keyboard.keeps(repeated)]).toEqual([[true, true, true], false]);
  });

  it("leaves the page a key it was given anew, and one the bar saw let go", () => {
    const { keyboard } = open();
    const enter = { type: "keyDown", code: "Enter", isAutoRepeat: false } as const;
    keyboard.takes(enter);
    const anew = keyboard.keeps(enter);
    keyboard.takes(enter);
    keyboard.takes({ ...enter, type: "keyUp" });
    expect([anew, keyboard.keeps({ ...enter, isAutoRepeat: true })]).toEqual([false, false]);
  });
});
