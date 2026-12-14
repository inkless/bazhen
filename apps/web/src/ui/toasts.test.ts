import { describe, expect, it } from "vitest";
import { TOAST_TIMEOUT, toast, toastQueue } from "./toasts.ts";

const timeouts = (add: (queue: ReturnType<typeof toastQueue>) => void) => {
  const queue = toastQueue();
  add(queue);
  return queue.visibleToasts.map((t) => t.timeout);
};

describe("toast", () => {
  it("closes a toast with nothing to act on after its timeout", () => {
    expect(timeouts((q) => toast("Copied", {}, q))).toEqual([TOAST_TIMEOUT]);
  });

  it("keeps a toast with an action until it is closed", () => {
    expect(
      timeouts((q) => toast("Agent closed", { action: { label: "Undo", onAction: () => {} } }, q)),
    ).toEqual([undefined]);
  });

  it("keeps a failure until it is closed", () => {
    expect(timeouts((q) => toast("Couldn't copy", { failure: true }, q))).toEqual([undefined]);
  });
});
