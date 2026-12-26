// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { UncopiedNotice } from "./UncopiedNotice.tsx";
import type { Uncopied } from "./clipboard-write.ts";

let root: Root | undefined;

beforeEach(() => vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true));

afterEach(() => {
  act(() => root?.unmount());
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

/** The notice of `uncopied`, with what its button calls. */
function shown(uncopied: Uncopied) {
  const parent = document.body.appendChild(document.createElement("div"));
  root = createRoot(parent);
  const calls: string[] = [];
  const notice = createElement(UncopiedNotice, {
    uncopied,
    onCopy: () => calls.push("copy"),
    toTerminal: () => calls.push("focus"),
  });
  act(() => root?.render(notice));
  return { parent, calls, button: parent.querySelector("button") };
}

it("offers Copy only for a text that may still be copied", () => {
  const all: Uncopied[] = [
    { text: "late", canCopy: true },
    { text: "late", canCopy: false },
    "too long",
  ];
  const offered = all.map((uncopied) => {
    const { parent } = shown(uncopied);
    const buttons = Array.from(parent.querySelectorAll("button"), (button) => button.textContent);
    act(() => root?.unmount());
    return buttons;
  });
  expect(offered).toEqual([["Copy"], [], []]);
});

it("copies on a key's press of Copy, and gives the terminal its focus back", () => {
  const { button, calls } = shown({ text: "late", canCopy: true });
  act(() => {
    for (const type of ["keydown", "keyup"]) {
      button?.dispatchEvent(new KeyboardEvent(type, { key: "Enter", bubbles: true }));
    }
  });
  expect(calls).toEqual(["copy", "focus"]);
});
