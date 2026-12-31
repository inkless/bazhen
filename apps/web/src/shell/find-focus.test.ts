// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FOCUS_SETTLES_MS, takeOnFocus } from "../terminal/take-on-focus.ts";
import { findFocus } from "./find-focus.ts";

/** Whether the page has the keyboard. */
let isInPage = true;
beforeEach(() => {
  isInPage = true;
  vi.useFakeTimers();
  vi.spyOn(document, "hasFocus").mockImplementation(() => isInPage);
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

/** A page of a terminal, a list and a document, each of which can have the focus. */
function page() {
  const root = document.createElement("div");
  root.id = "root";
  document.body.append(root);
  const [term, list, pane] = ["term", "list", "pane"].map((id) => {
    const one = document.createElement("div");
    one.id = id;
    one.tabIndex = -1;
    root.append(one);
    return one;
  });
  if (term === undefined || list === undefined || pane === undefined) throw new Error("no page");
  return { focus: findFocus(window), root, term, list, pane };
}
const focused = () => document.activeElement?.id;

/** How often the terminal in `term` is taken from another device by the focus it gets. */
function takes(term: HTMLElement) {
  const take = vi.fn<() => void>();
  const env = {
    setTimeout: (run: () => void, ms: number) => window.setTimeout(run, ms),
    clearTimeout: (timer: number) => window.clearTimeout(timer),
    visible: () => true,
    onVisibility: () => () => undefined,
  };
  takeOnFocus(term, term, env, {
    holdsFocus: () => document.activeElement === term,
    hasSelection: () => false,
    inTurn: (step) => step(),
    take,
  }).attached(true);
  return () => {
    vi.advanceTimersByTime(FOCUS_SETTLES_MS);
    return take.mock.calls.length;
  };
}

describe("the focus of a page while the bar that finds words has the keyboard", () => {
  it("goes back to a terminal without taking that from another device", () => {
    const { focus, term, pane } = page();
    term.focus();
    focus.leave();
    const taken = takes(term);
    focus.giveBack(pane);
    expect([focused(), taken()]).toEqual(["term", 0]);
  });

  it("goes back to where the person was last, not where the bar was first asked for", () => {
    const { focus, term, list, pane } = page();
    list.focus();
    focus.leave();
    term.focus();
    focus.leave();
    const during = document.activeElement === document.body;
    focus.giveBack(pane);
    expect([during, focused()]).toEqual([true, "term"]);
  });

  it("goes back to what had it once a dialog opened from the bar has gone", async () => {
    const { focus, root, term, pane } = page();
    term.focus();
    focus.leave();
    root.setAttribute("aria-hidden", "true");
    focus.giveBack(pane);
    const during = document.activeElement === document.body;
    root.removeAttribute("aria-hidden");
    await Promise.resolve();
    vi.advanceTimersByTime(100);
    expect([during, focused()]).toEqual([true, "term"]);
  });

  it("is given to the document the next time, once the person stayed elsewhere", () => {
    const { focus, term, list, pane } = page();
    term.focus();
    focus.leave();
    list.focus();
    focus.stay();
    list.blur();
    focus.giveBack(pane);
    expect(focused()).toBe("pane");
  });

  it("stays over a search with a terminal the person has just gone to, which is taken as ever", () => {
    const { focus, term, pane } = page();
    const taken = takes(term);
    term.focus();
    const release = focus.hold(pane);
    // As the browser does to what is out of reach.
    term.blur();
    release();
    expect([focused(), taken()]).toEqual(["term", 1]);
  });

  it("isn't given back after a search where the keyboard went to the bar meanwhile", () => {
    const { focus, term, pane } = page();
    term.focus();
    const release = focus.hold(pane);
    isInPage = false;
    focus.leave();
    release();
    expect(document.activeElement).toBe(document.body);
  });
});
