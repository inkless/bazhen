// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { mounted } from "../needs-you/needs.fixture.ts";
import { wireId } from "./shells.fixture.ts";
import { useShellAttempts, useShellClose } from "./close.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const SHELL = { id: "s1", generation: 3, label: "larkspur" };
const refused = () =>
  Promise.reject(
    Object.assign(new Error("away"), { problem: { code: "unavailable", message: "Away." } }),
  );

/** Closes `SHELL`, each close answered by the next of `replies`; gives what the last came to. */
function closing(...replies: (() => unknown)[]) {
  const page = mount(() => replies.shift()?.());
  const seen: ReturnType<typeof useShellClose>[] = [];
  const Probe = () => {
    seen.push(useShellClose(useShellAttempts()));
    return null;
  };
  page.render(createElement(Probe));
  return () =>
    act(async () => {
      await seen
        .at(-1)?.(SHELL, null)
        .catch(() => undefined);
    });
}

const toasts = () => document.querySelectorAll(".toast:not([data-exiting])").length;

describe("useShellClose", () => {
  it("takes a refusal's toast away once the shell is closed again", async () => {
    const close = closing(refused, () => ({ eventIds: [], terminalId: wireId("term", 1) }));
    await close();
    const before = toasts();
    await close();
    expect([before, toasts()]).toEqual([1, 0]);
  });
});
