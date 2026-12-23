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

/** Draws a page with `problems` twice, each time as a new list, and gives the failures it shows. */
function said(problems: readonly string[]) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  for (const now of [problems, [...problems]]) {
    act(() =>
      root.render(createElement(ToastsProvider, null, createElement(Says, { problems: now }))),
    );
  }
  return [...document.querySelectorAll(".toast-failure")].map((toast) => toast.textContent);
}

describe("the toast for stored settings that can't be used", () => {
  it("says each one and why, once however often the page draws", () => {
    expect(said(["a: not JSON", "b: empty"])).toEqual([
      "Some settings on this device can't be used. a: not JSON. b: empty.",
    ]);
  });

  it("isn't shown when every setting can be used", () => {
    expect(said([])).toEqual([]);
  });
});
