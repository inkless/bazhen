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

  it("says a close that stands in the daemon's words, as no failure, and takes it as done", async () => {
    const stays = "it can't be reached. It stays closing.";
    const page = mount(() =>
      Promise.reject(
        Object.assign(new Error(stays), {
          problem: { code: "unavailable", message: stays, closing: "Bazhen goes on." },
        }),
      ),
    );
    const seen: ReturnType<typeof useShellClose>[] = [];
    const Probe = () => {
      seen.push(useShellClose(useShellAttempts()));
      return null;
    };
    page.render(createElement(Probe));
    const came: unknown[] = [];
    await act(async () => came.push(await seen.at(-1)?.(SHELL, null)));
    expect([
      came,
      document
        .querySelector(".toast")
        ?.textContent?.includes(`larkspur is still closing. Bazhen goes on.`),
      document.querySelectorAll(".toast-failure").length,
    ]).toEqual([[null], true, 0]);
  });
});
