// @vitest-environment happy-dom
import { act, createElement, createRef } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { DetailsButton, DetailsContext, type DetailsDoor } from "./DetailsButton.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

/** The button's text under `door`, once pressed, and whether it says it is pressed. */
function pressed(door: DetailsDoor | null) {
  const box = document.createElement("div");
  const root = createRoot(box);
  act(() =>
    root.render(createElement(DetailsContext, { value: door }, createElement(DetailsButton))),
  );
  act(() => box.querySelector("button")?.click());
  const button = box.querySelector("button");
  const said = [button?.textContent, button?.getAttribute("aria-pressed")];
  act(() => root.unmount());
  return said;
}

it("asks for Details, says whether they are open beside the screen, and is nothing without any", () => {
  let presses = 0;
  const door = { press: () => (presses += 1), button: createRef<HTMLButtonElement>() };
  const doors = [door, { ...door, isOpen: true }, { ...door, isOpen: false }, null];
  expect(doors.map(pressed)).toEqual([
    ["Details", null],
    ["Details", "true"],
    ["Details", "false"],
    [undefined, undefined],
  ]);
  expect(presses).toBe(3);
});
