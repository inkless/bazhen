// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { LinkNotice } from "./LinkNotice.tsx";
import type { LinkShown } from "./links.ts";

let root: Root | undefined;

beforeEach(() => vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true));

afterEach(() => {
  act(() => root?.unmount());
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

/** What is said of a link that `by` opens, and what its button calls. */
function shown(by: LinkShown["by"]) {
  const parent = document.body.appendChild(document.createElement("div"));
  root = createRoot(parent);
  const opened: string[] = [];
  const link = { address: "https://a.example/x", by, isLow: false };
  const notice = createElement(LinkNotice, { link, onOpen: () => opened.push(link.address) });
  act(() => root?.render(notice));
  return { parent, opened };
}

it("has a button only for a link that waits for it, which a screen reader is told of", () => {
  const all = (["click", "ctrl", "button"] as const).map((by) => {
    const { parent } = shown(by);
    const said = [parent.querySelector("[role=status]")?.textContent, parent.textContent];
    act(() => root?.unmount());
    return said;
  });
  expect(all).toEqual([
    [undefined, "https://a.example/x"],
    [undefined, "Ctrl+click opens https://a.example/x"],
    ["https://a.example/x", "https://a.example/xOpen"],
  ]);
});

it("opens the link by its button", () => {
  const { parent, opened } = shown("button");
  act(() => {
    for (const type of ["keydown", "keyup"]) {
      parent
        .querySelector("button")
        ?.dispatchEvent(new KeyboardEvent(type, { key: "Enter", bubbles: true }));
    }
  });
  expect(opened).toEqual(["https://a.example/x"]);
});
