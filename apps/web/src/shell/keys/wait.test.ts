// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { SETTLE_MS, type Wait, useWait } from "./wait.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const button = (id: string) => createElement("button", { key: id, id });

it("begins as focus comes to another part or to the page, and never ends sooner by a key it holds", () => {
  const clock = { at: 1000 };
  vi.spyOn(performance, "now").mockImplementation(() => clock.at);
  const early = vi.fn<() => void>();
  let wait: Wait | undefined;
  function Page() {
    wait = useWait(early);
    return createElement(
      "main",
      {},
      button("elsewhere"),
      createElement(
        "section",
        { "data-part": "", onFocusCapture: wait.arrive },
        createElement("div", { "data-part": "" }, button("one"), button("two")),
        createElement("div", { "data-part": "" }, button("other")),
      ),
    );
  }
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  act(() => root.render(createElement(Page)));
  const holds = (timeStamp: number) => wait?.holds({ timeStamp });
  /** Whether a key pressed at once is held as focus comes to `id` long after it went anywhere. */
  const waitsAt = (id: string) => {
    clock.at += 10 * SETTLE_MS;
    act(() => document.getElementById(id)?.focus());
    return holds(clock.at);
  };
  const seen = ["one", "two", "other", "elsewhere", "other"].map(waitsAt);
  expect([seen, early.mock.calls.length]).toEqual([[true, false, true, false, true], 3]);

  // Pressed on a busy page before what it meets came up.
  const came = clock.at;
  const old = holds(came - 300);
  expect([old, holds(came + 210), holds(came + 210 + SETTLE_MS)]).toEqual([true, true, false]);
  act(() => root.unmount());
});
