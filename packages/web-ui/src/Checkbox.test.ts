// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { Checkbox, type CheckboxProps } from "./Checkbox.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

/** A checkbox for `over`, and what it was turned to since. */
function drawn(over: Partial<CheckboxProps> = {}) {
  const turned: boolean[] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const props = {
    isSelected: false,
    onChange: (isSelected: boolean) => turned.push(isSelected),
    children: "Keep git",
    ...over,
  };
  act(() => root.render(createElement(Checkbox, props)));
  return turned;
}

const press = (selector: string) =>
  act(() => document.querySelector<HTMLElement>(selector)?.click());

describe("Checkbox", () => {
  it("is ticked only while it is selected, and says so", () => {
    const seen = [false, true].map((isSelected) => {
      drawn({ isSelected });
      const box = [...document.querySelectorAll<HTMLInputElement>("[type=checkbox]")].at(-1);
      return [box?.checked, box?.closest("label")?.querySelectorAll("svg").length];
    });
    expect(seen).toEqual([
      [false, 0],
      [true, 1],
    ]);
  });

  it("is turned by a press on its words as on its box, to what it isn't", () => {
    const turned = drawn({ isSelected: true });
    press(".checkbox-label");
    press(".checkbox-box");
    expect(turned).toEqual([false, false]);
  });

  it("isn't turned while it is disabled", () => {
    const turned = drawn({ isDisabled: true });
    press(".checkbox-box");
    expect(turned).toEqual([]);
  });
});
