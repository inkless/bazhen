// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { ColoursSwitch } from "./ColoursSwitch.tsx";
import { ownThemeStore } from "./story-kit.tsx";
import { COLOURS, COLOURS_NAMES } from "./terminal-values.ts";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const tiles = () => [...document.querySelectorAll("[role=radiogroup] label")];
/** What a tile is read out as: its preview is for the eye alone. */
const nameOf = (tile: Element) =>
  [...tile.childNodes]
    .filter((node) => node.nodeType === Node.TEXT_NODE)
    .map((node) => node.textContent)
    .join("");

const picked = () =>
  tiles()
    .filter((tile) => tile.querySelector("input")?.checked)
    .map(nameOf);

function open() {
  const store = ownThemeStore();
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  act(() => root.render(createElement(ColoursSwitch, { store })));
  return store;
}

describe("ColoursSwitch", () => {
  it("has a tile for each theme by its name, the page's own picked", () => {
    open();
    expect([tiles().map(nameOf), picked()]).toEqual([
      COLOURS.map((colours) => COLOURS_NAMES[colours]),
      ["Bazhen"],
    ]);
  });

  it("chooses the one pressed, and shows one chosen elsewhere", () => {
    const store = open();
    const gruvbox = tiles().find((tile) => nameOf(tile) === "Gruvbox");
    act(() => gruvbox?.querySelector("input")?.click());
    const chosen = [store.colours(), picked()];
    act(() => store.chooseColours("bazhen"));
    expect([chosen, picked()]).toEqual([["gruvbox", ["Gruvbox"]], ["Bazhen"]]);
  });
});
