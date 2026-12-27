// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { PanelCorner, type PanelCornerProps } from "./PanelCorner.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

afterEach(() => document.body.replaceChildren());

/** Draws `props` as Shells' corner, presses each of its buttons, and answers their names. */
function corner(props: Omit<PanelCornerProps, "panel" | "action">) {
  const box = document.body.appendChild(document.createElement("div"));
  const root = createRoot(box);
  act(() =>
    root.render(createElement(PanelCorner, { panel: "Shells", action: "dock.toggle", ...props })),
  );
  const buttons = [...box.querySelectorAll("button")];
  for (const button of buttons) act(() => button.click());
  const names = buttons.map((button) => button.getAttribute("aria-label"));
  act(() => root.unmount());
  return names;
}

describe("PanelCorner", () => {
  it.each([
    ["right", false, ["Move to the right", "Full size", "Hide Shells"]],
    ["bottom", true, ["Move to the bottom", "Back to its size", "Hide Shells"]],
  ] as const)("moves to the %s, sizes and hides its panel, in that order", (to, isFull, names) => {
    const asked: string[] = [];
    const said = corner({
      move: { to, onMove: () => asked.push("move") },
      size: { isFull, onToggle: () => asked.push("size") },
      onHide: () => asked.push("hide"),
    });
    expect([said, asked]).toEqual([names, ["move", "size", "hide"]]);
  });

  it("only hides a panel of one place and one size", () => {
    expect(corner({ onHide: () => undefined })).toEqual(["Hide Shells"]);
  });
});
