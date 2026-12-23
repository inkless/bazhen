// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import type { Host } from "../../host/host.ts";
import { HostContext } from "../../host/hooks.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { AttachCommand } from "./AttachCommand.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
afterEach(unmount);

const COMMAND = "bazhen terminals attach term_1";

/** The command drawn on the fake host, or on what `over` makes of it. */
function drawn(over: Partial<Host> = {}) {
  const { host, element, render } = mount();
  const on = { ...host.host, ...over };
  render(
    createElement(HostContext, { value: on }, createElement(AttachCommand, { command: COMMAND })),
  );
  return { host, element };
}

const pressCopy = () =>
  act(async () =>
    document.querySelector<HTMLElement>('button[aria-label="Copy the attach command"]')?.click(),
  );

/** Each toast: whether it interrupts a reader or waits, and what it says. */
const toasts = () =>
  [...document.querySelectorAll(".toast-content")].map((e) => [
    e.getAttribute("role"),
    e.textContent,
  ]);

describe("AttachCommand", () => {
  it("copies the command as it is shown, and says so", async () => {
    const { host, element } = drawn();
    await pressCopy();
    expect([element.querySelector("code")?.textContent, host.copied, toasts()]).toEqual([
      COMMAND,
      [COMMAND],
      [["status", "Copied the attach command."]],
    ]);
  });

  it("says a copy the browser refused didn't happen, and how to copy it by hand", async () => {
    drawn({ copy: () => Promise.reject(new Error("denied")) });
    await pressCopy();
    expect(toasts()).toEqual([
      ["alert", "The attach command wasn't copied. Select it in Details and copy it from there."],
    ]);
  });

  it("shows the command with no Copy where the page has no clipboard", () => {
    const { element } = drawn({ capabilities: new Set() });
    expect([element.querySelector("code")?.textContent, element.querySelector("button")]).toEqual([
      COMMAND,
      null,
    ]);
  });

  it("selects the whole command once the keyboard reaches it", () => {
    const { element } = drawn({ capabilities: new Set() });
    const command = element.querySelector<HTMLElement>('[aria-label="Attach command"]');
    act(() => command?.focus());
    expect([command?.tabIndex, getSelection()?.toString()]).toEqual([0, COMMAND]);
  });
});
