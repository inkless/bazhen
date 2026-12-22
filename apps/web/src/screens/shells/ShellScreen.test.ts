// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { OpenShell } from "./notice.ts";
import { ShellScreen, type ShellScreenProps } from "./ShellScreen.tsx";
import { NOW, openShell } from "./shells.fixture.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** The screen of `shell`, and what its buttons asked for. */
function draw(shell: OpenShell | null, over: Partial<ShellScreenProps> = {}) {
  const asked: unknown[] = [];
  const container = document.body.appendChild(document.createElement("div"));
  const root = createRoot(container);
  roots.push(root);
  const onOffer = (...offer: unknown[]) => asked.push(offer);
  act(() => root.render(createElement(ShellScreen, { shell, now: NOW, onOffer, ...over })));
  return { asked, container, buttons: [...container.querySelectorAll("button")] };
}

const LOST = openShell({ id: "s1", state: "lost" });

describe("ShellScreen", () => {
  it("names the shell and how it stands, and says whose it is and where", () => {
    const { container } = draw(LOST);
    expect([
      container.querySelector("h1")?.getAttribute("aria-label"),
      container.querySelector(".terminal-head-sub")?.textContent,
    ]).toEqual(["larkspur, lost", "Standalone shell · /home/dev/src/larkspur"]);
  });

  it("asks for what is pressed, of this shell", () => {
    const { asked, buttons } = draw(LOST);
    act(() => buttons.find((button) => button.textContent === "Restart")?.click());
    expect(asked).toEqual([["s1", "restart"]]);
  });

  it("takes no second action while one is on its way", () => {
    expect(draw(LOST, { pending: true }).buttons.map((button) => button.disabled)).toEqual([
      true,
      true,
    ]);
  });

  it("leads from a closed shell to Needs you", () => {
    const { container } = draw(null);
    expect([
      container.querySelector(".empty-state-title")?.textContent,
      container.querySelector("a")?.getAttribute("href"),
    ]).toEqual(["This shell is closed.", "/needs-you"]);
  });
});
