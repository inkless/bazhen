import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type Left, leavingFrom } from "./leaving.ts";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

/** A frame that has drawn its page, in a browser that empties it for a click it blocks, or doesn't. */
function framed({ doesEmpty = true } = {}) {
  const seen: (Left | "step back" | "emptied")[] = [];
  let isEmpty = false;
  const leaving = leavingFrom({
    history: { back: () => seen.push("step back") },
    doesEmpty,
    onEmptied: () => seen.push("emptied"),
  });
  const load = (is: "page" | "empty") => {
    isEmpty = is === "empty";
    leaving.onLoad(isEmpty);
  };
  /** The page is there again, and not loaded yet. */
  const comes = () => {
    isEmpty = false;
  };
  load("page");
  return {
    seen,
    leaving,
    load,
    comes,
    click: () =>
      leaving.leave(
        (left) => seen.push(left),
        () => isEmpty,
      ),
  };
}

describe("leaving a frame", () => {
  it("goes on at once where the browser adds no step", () => {
    const { seen, click } = framed({ doesEmpty: false });
    click();
    click();
    expect(seen).toEqual(["whole", "whole"]);
  });

  it("takes back the step the browser added, and goes on once the frame is as it was", () => {
    const { seen, click, load } = framed();
    click();
    expect(seen).toEqual([]);
    load("empty");
    expect(seen).toEqual(["step back"]);
    load("page");
    expect(seen).toEqual(["step back", "back"]);
  });

  it("waits for a slow browser to empty the frame, and to bring the page back", () => {
    const { seen, click, load, comes } = framed();
    click();
    vi.advanceTimersByTime(2000);
    load("empty");
    comes();
    vi.advanceTimersByTime(2000);
    expect(seen).toEqual(["step back"]);
    load("page");
    vi.runAllTimers();
    expect(seen).toEqual(["step back", "back"]);
  });

  it("says so where the step back leaves the frame empty, as after a jump", () => {
    const { seen, click, load } = framed();
    click();
    load("empty");
    load("empty");
    expect(seen).toEqual(["step back", "empty"]);
  });

  it("goes on soon where the step back brings nothing and the browser doesn't say so", () => {
    const { seen, click, load } = framed();
    click();
    load("empty");
    vi.advanceTimersByTime(400);
    expect(seen).toEqual(["step back", "empty"]);
    vi.runAllTimers();
    expect(seen).toEqual(["step back", "empty"]);
  });

  it("takes no step back for a load of the page itself, after a jump or before it was whole", () => {
    const { seen, click, load } = framed();
    load("page");
    click();
    load("page");
    expect(seen).toEqual([]);
    load("empty");
    load("page");
    expect(seen).toEqual(["step back", "back"]);
  });

  it("goes on where the browser empties the frame before it tells of the block", () => {
    const { seen, click, load } = framed();
    load("empty");
    click();
    load("page");
    vi.runAllTimers();
    expect(seen).toEqual(["step back", "back"]);
  });

  it("loses no click where the frame never loads", () => {
    const { seen, click, load } = framed();
    click();
    vi.runAllTimers();
    expect(seen).toEqual(["whole"]);
    click();
    load("empty");
    vi.runAllTimers();
    expect(seen).toEqual(["whole", "step back", "empty"]);
  });

  it("goes on only once however often it is asked meanwhile", () => {
    const { seen, click, load } = framed();
    click();
    click();
    load("empty");
    click();
    load("page");
    vi.runAllTimers();
    expect(seen).toEqual(["step back", "back"]);
  });

  it("goes nowhere, and takes no step back, once the person has gone elsewhere", () => {
    const gone = framed();
    gone.click();
    gone.leaving.stop();
    vi.runAllTimers();
    expect(gone.seen).toEqual([]);

    const moved = framed();
    moved.click();
    moved.leaving.onMove();
    moved.load("empty");
    vi.runAllTimers();
    expect(moved.seen).toEqual(["emptied"]);
  });

  it("tells of a frame emptied for no click", () => {
    const { seen, load } = framed({ doesEmpty: false });
    load("empty");
    vi.runAllTimers();
    expect(seen).toEqual(["emptied"]);
  });
});
