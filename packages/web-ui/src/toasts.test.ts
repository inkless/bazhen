import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  holdIfHidden,
  holdWhileHidden,
  regionHeld,
  TOAST_TIMEOUT,
  toast,
  toastQueue,
} from "./toasts.ts";

const timeouts = (add: (queue: ReturnType<typeof toastQueue>) => void) => {
  const queue = toastQueue();
  add(queue);
  return queue.visibleToasts.map((t) => t.timeout);
};

describe("toast", () => {
  it("closes a toast with nothing to act on after its timeout", () => {
    expect(timeouts((q) => toast("Copied", {}, q))).toEqual([TOAST_TIMEOUT]);
    expect(timeouts((q) => toast("Still closing", { timeout: 9000 }, q))).toEqual([9000]);
  });

  it("keeps a toast with an action until it is closed", () => {
    expect(
      timeouts((q) => toast("Agent closed", { action: { label: "Undo", onAction: () => {} } }, q)),
    ).toEqual([undefined]);
  });

  it("keeps a failure until it is closed", () => {
    expect(timeouts((q) => toast("Couldn't copy", { failure: true }, q))).toEqual([undefined]);
  });

  it("carries a detail after its message", () => {
    const queue = toastQueue();
    toast("Couldn't start reviewer", { detail: "The daemon refused it.", failure: true }, queue);
    expect(queue.visibleToasts.map((t) => t.content)).toEqual([
      {
        message: "Couldn't start reviewer",
        detail: "The daemon refused it.",
        action: undefined,
        failure: true,
      },
    ]);
  });

  it("takes an empty detail for none", () => {
    const queue = toastQueue();
    toast("Copied", { detail: "" }, queue);
    expect(queue.visibleToasts.map((t) => t.content.detail)).toEqual([undefined]);
  });
});

/** A page whose visibility the test sets, telling whoever listens. */
const page = () => {
  let hidden = false;
  const listeners = new Set<() => void>();
  return {
    hidden: () => hidden,
    onChange: (changed: () => void) => {
      listeners.add(changed);
      return () => listeners.delete(changed);
    },
    set: (now: boolean) => {
      hidden = now;
      for (const changed of listeners) changed();
    },
  };
};
/** A queue holding one toast whose timer has started, as drawing it starts it. */
const shown = () => {
  const queue = toastQueue();
  toast("Copied", {}, queue);
  queue.visibleToasts[0]?.timer?.reset(TOAST_TIMEOUT);
  return queue;
};

/**
 * A region React Aria pauses the queue for while it is hovered: its `data-hovered`, React Aria's
 * own hover, and CSS's `:hover`, which a pointer leaving while the page is hidden ends alone.
 */
const hoverable = (queue: ReturnType<typeof toastQueue>) => {
  const state = { aria: false, css: false };
  return {
    element: {
      hasAttribute: (name: string) => name === "data-hovered" && state.aria,
      matches: (selectors: string) => selectors.includes(":hover") && state.css,
    },
    hoverStart: () => {
      state.aria = true;
      state.css = true;
      queue.pauseAll();
    },
    hoverEnd: () => {
      state.aria = false;
      state.css = false;
      queue.resumeAll();
    },
    pointerLeftUnseen: () => {
      state.css = false;
    },
  };
};

describe("a toast while the page is hidden", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("doesn't close while the page is hidden, and closes once it has been shown its time", () => {
    const queue = shown();
    const visibility = page();
    holdWhileHidden(queue, visibility, () => false);
    const seen: number[] = [];
    visibility.set(true);
    vi.advanceTimersByTime(TOAST_TIMEOUT * 2);
    seen.push(queue.visibleToasts.length);
    visibility.set(false);
    vi.advanceTimersByTime(TOAST_TIMEOUT);
    seen.push(queue.visibleToasts.length);
    expect(seen).toEqual([1, 0]);
  });

  it("stays held when the page is shown while the region is hovered or focused", () => {
    const queue = shown();
    const visibility = page();
    holdWhileHidden(queue, visibility, () => true);
    visibility.set(true);
    visibility.set(false);
    vi.advanceTimersByTime(TOAST_TIMEOUT * 2);
    expect(queue.visibleToasts.length).toBe(1);
  });

  it("leaves a region React Aria still has hovered to React Aria when the page is shown", () => {
    // The pointer leaves while the page is hidden: CSS's :hover ends, React Aria's hover ends only
    // later. Had the page resumed too, React Aria's resume would start a second timer, which
    // pausing on the next hover leaves running.
    const queue = shown();
    const visibility = page();
    const region = hoverable(queue);
    holdWhileHidden(queue, visibility, () => regionHeld(region.element));
    region.hoverStart();
    visibility.set(true);
    region.pointerLeftUnseen();
    visibility.set(false);
    region.hoverEnd();
    region.hoverStart();
    vi.advanceTimersByTime(TOAST_TIMEOUT * 2);
    expect(queue.visibleToasts.length).toBe(1);
  });

  it("holds a toast that appears while the page is hidden", () => {
    const visibility = page();
    visibility.set(true);
    const queue = shown();
    holdIfHidden(queue, visibility);
    vi.advanceTimersByTime(TOAST_TIMEOUT * 2);
    expect(queue.visibleToasts.length).toBe(1);
  });
});
