// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { useSettingsProblemsToast } from "./settings-problems.ts";
import { ToastsProvider } from "./toasts.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

function Says({ problems }: { problems: readonly string[] }) {
  useSettingsProblemsToast(problems);
  return null;
}

/** Draws a page with each of `lists` in turn, and gives the failures it shows. */
function said(...lists: (readonly string[])[]) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  for (const now of lists) {
    act(() =>
      root.render(createElement(ToastsProvider, null, createElement(Says, { problems: now }))),
    );
  }
  return [...document.querySelectorAll(".toast-failure")].map((toast) => toast.textContent);
}

/** How many failures the page shows. */
const toasts = () => document.querySelectorAll(".toast-failure").length;

describe("the toast for stored settings that can't be used", () => {
  it("says each one and why, once however often the page draws", () => {
    expect(said(["a: not JSON", "b: empty"], ["a: not JSON", "b: empty"])).toEqual([
      "Some settings on this device can't be used. a: not JSON. b: empty.Settings",
    ]);
  });

  it("leads to Settings", () => {
    window.history.replaceState(null, "", "/tasks");
    said(["a: not JSON"]);
    const button = [...document.querySelectorAll("button")].find(
      (b) => b.textContent === "Settings",
    );
    act(() => button?.click());
    expect(window.location.pathname).toBe("/settings");
  });

  it("doesn't lead to Settings for the terminal keys alone, which aren't set there", () => {
    expect(said(["bazhen.keyMap: not JSON"])).toEqual([
      "Some settings on this device can't be used. bazhen.keyMap: not JSON.",
    ]);
  });

  it("lists only what is left once one is fixed", () => {
    expect(said(["a: not JSON", "b: empty"], ["b: empty"])).toEqual([
      "Some settings on this device can't be used. b: empty.Settings",
    ]);
  });

  it("stays closed once the person closed it, though one is fixed since", () => {
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    roots.push(root);
    const draw = (problems: string[]) =>
      act(() =>
        root.render(createElement(ToastsProvider, null, createElement(Says, { problems }))),
      );
    draw(["a: not JSON", "b: empty"]);
    const before = toasts();
    act(() => document.querySelector<HTMLElement>('.toast [aria-label="Close"]')?.click());
    draw(["b: empty"]);
    expect([before, toasts()]).toEqual([1, 0]);
  });

  it("closes once every setting can be used", () => {
    expect(said(["b: empty"], [])).toEqual([]);
  });

  it("isn't shown when every setting can be used", () => {
    expect(said([])).toEqual([]);
  });
});
