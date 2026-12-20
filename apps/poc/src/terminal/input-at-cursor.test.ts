import { describe, expect, it } from "vitest";
import { keepInputAtCursor, placeInputAtCursor } from "./input-at-cursor.ts";

/**
 * A terminal of `cols` by `rows` 9×20 px cells, its cursor at `x`, `y`, and its input where
 * xterm.js last put it: on row 17 of an 18-row grid.
 */
function shown(cols: number, rows: number, x: number, y: number) {
  const textarea = { style: { top: "340px", left: "0px" } };
  const term = { cols, rows, textarea, buffer: { active: { cursorX: x, cursorY: y } } };
  const screen = { getBoundingClientRect: () => ({ width: cols * 9, height: rows * 20 }) };
  return { term, screen, textarea };
}

describe("the terminal's input, once its screen has changed size", () => {
  it("sits on the cursor's cell when the grid shrank under it, inside the screen", () => {
    const { term, screen, textarea } = shown(34, 15, 3, 14);
    placeInputAtCursor(term, screen);
    expect(textarea.style).toEqual({ top: "280px", left: "27px" });
  });

  it("sits in the last column for a cursor past it, as xterm.js keeps it", () => {
    const { term, screen, textarea } = shown(20, 15, 25, 0);
    placeInputAtCursor(term, screen);
    expect(textarea.style).toEqual({ top: "0px", left: "171px" });
  });

  it("leaves a terminal not yet opened, which has no input", () => {
    const { term, screen } = shown(34, 15, 3, 14);
    expect(() => placeInputAtCursor({ ...term, textarea: undefined }, screen)).not.toThrow();
  });
});

/** The view's triggers for a placement: the grid's resize and its screen's. */
function kept(term: ReturnType<typeof shown>["term"], screen: ReturnType<typeof shown>["screen"]) {
  const fired = { resize: () => {}, screenResize: () => {} };
  const onResize = (listener: (size: { cols: number; rows: number }) => void) => {
    fired.resize = () => listener({ cols: term.cols, rows: term.rows });
    return { dispose: () => {} };
  };
  const watch = (_: typeof screen, changed: () => void) => {
    fired.screenResize = changed;
    return () => {};
  };
  keepInputAtCursor({ ...term, onResize }, screen, watch);
  return fired;
}

describe("the terminal's input, kept on the cursor", () => {
  it("moves on a resize that leaves the screen its size, which no observer of it is told", () => {
    const { term, screen, textarea } = shown(34, 15, 3, 14);
    kept(term, screen).resize();
    expect(textarea.style).toEqual({ top: "280px", left: "27px" });
  });

  it("moves when the screen takes its size late, as xterm.js sizes one out of view", () => {
    const { term, screen, textarea } = shown(34, 15, 3, 14);
    kept(term, screen).screenResize();
    expect(textarea.style).toEqual({ top: "280px", left: "27px" });
  });
});
