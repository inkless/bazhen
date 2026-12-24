// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { deviceStorageOf } from "../../host/device-storage.ts";
import { NeedsYouScreen } from "./NeedsYou.tsx";
import { mounted, needRow, needsBody } from "./needs.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
});

/** The subscription the screen opened of what needs the person. */
function subOf(sent: ReturnType<typeof mount>["fake"]["sent"]): number {
  const open = sent.find((s) => s.type === "open" && s.view === "needs_you");
  if (open?.type !== "open") throw new Error("the screen opened no view");
  return open.sub;
}

/** Types `value` into the page's one box, as a person would: what the box then holds. */
function type(value: string): string {
  const field = document.querySelector("textarea");
  if (field === null) throw new Error("no box");
  act(() => {
    field.focus();
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(
      field,
      value,
    );
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  return field.value;
}

// Alone in its file: happy-dom's storage goes on calling the `setItem` it was first asked for, so
// a watch set after any other test's write would see nothing.
it("puts the words typed to an agent in no storage, no log, no address and no request", () => {
  const words = "only for lark-3";
  const stores = vi.spyOn(Storage.prototype, "setItem");
  const logs = (["debug", "error", "info", "log", "warn"] as const).map((level) =>
    vi.spyOn(console, level).mockImplementation(() => undefined),
  );
  deviceStorageOf(window).write("watched", "yes");
  const { fake, host, render } = mount();
  render(createElement(NeedsYouScreen, { now: 0 }));
  const sub = subOf(fake.sent);
  const asked = needRow("a", { kind: "escalation", actions: ["reply", "dismiss"] });
  act(() => fake.view(sub, needsBody([asked])));
  const typed = type(words);
  act(() => fake.view(sub, needsBody([])));
  render(null);
  act(() => void window.dispatchEvent(new Event("pagehide")));
  expect([typed, stores.mock.calls, logs.flatMap((log) => log.mock.calls)]).toEqual([
    words,
    [["watched", "yes"]],
    [],
  ]);
  const elsewhere = [[...host.stored], window.history.state, window.location.search, fake.sent];
  expect(JSON.stringify(elsewhere)).not.toContain(words);
});
