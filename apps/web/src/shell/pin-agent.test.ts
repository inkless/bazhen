// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import { fakeSubjects, wireId } from "../subjects/subjects.fixture.ts";
import { usePinAgent } from "./pin-agent.ts";
import { ToastsProvider } from "./toasts.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const refused = (message: string) =>
  Promise.reject(Object.assign(new Error(message), { problem: { code: "conflict", message } }));

/** Pins agent "@lark-3", or unpins it, refused with `message`: the toasts said. */
async function toasts(pinned: boolean, message: string) {
  const fake = fakeSubjects(() => refused(message));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const seen: ReturnType<typeof usePinAgent>[] = [];
  const Probe = () => {
    seen.push(usePinAgent());
    return null;
  };
  const page = createElement(ToastsProvider, null, createElement(Probe));
  act(() => root.render(createElement(fake.Provide, null, page)));
  await act(async () => {
    seen[0]?.(wireId("agent", 1), "@lark-3", pinned);
    await Promise.resolve();
  });
  const said = [...document.querySelectorAll(".toast")].map((e) => e.textContent);
  act(() => root.unmount());
  return said;
}

describe("usePinAgent", () => {
  it("says a failure in a toast that names what was asked, the agent and why", async () => {
    expect([
      await toasts(true, "It has ended."),
      await toasts(false, "The store is shut."),
    ]).toEqual([
      [expect.stringMatching(/^Pin didn't go through for .*lark-3.*It has ended\./)],
      [expect.stringMatching(/^Unpin didn't go through for .*lark-3.*The store is shut\./)],
    ]);
  });
});
