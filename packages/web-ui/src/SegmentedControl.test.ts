// @vitest-environment happy-dom
import { act, createElement, useState } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { SegmentedControl, type SegmentedControlProps } from "./SegmentedControl.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

function Views() {
  const [selected, onSelect] = useState<"one" | "two">("one");
  const props: SegmentedControlProps<"one" | "two"> = {
    mode: "tabs",
    label: "Views",
    items: [
      { id: "one", label: "One" },
      { id: "two", label: "Two" },
    ],
    selected,
    onSelect,
    children: `the panel of ${selected}`,
  };
  return createElement(SegmentedControl<"one" | "two">, props);
}

/** What the selected tab says it controls. */
const controlled = () => {
  const tab = document.querySelector('[role="tab"][aria-selected="true"]');
  return document.getElementById(tab?.getAttribute("aria-controls") ?? "")?.textContent;
};

describe("SegmentedControl", () => {
  it("has the selected tab name its own panel, also once another was picked", () => {
    const element = document.createElement("div");
    document.body.append(element);
    const root = createRoot(element);
    roots.push(root);
    act(() => root.render(createElement(Views)));
    const first = controlled();
    act(() => document.querySelector<HTMLElement>('[role="tab"]:last-child')?.click());
    expect([first, controlled()]).toEqual(["the panel of one", "the panel of two"]);
  });
});
