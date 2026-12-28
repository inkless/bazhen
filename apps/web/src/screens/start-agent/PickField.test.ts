// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { PickField, usePick } from "./PickField.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

function Field({ isDisabled }: { readonly isDisabled: boolean }) {
  const pick = usePick();
  const children = createElement("p", null, "the list");
  const props = { label: "Fruit", chosen: "Pear", describedBy: "why", isDisabled, pick, children };
  return createElement(PickField, props);
}

/** The field, and what draws it again as one that can or can't be used. */
function draw() {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const render = (isDisabled: boolean) =>
    act(() => root.render(createElement(Field, { isDisabled })));
  render(false);
  return render;
}

const button = () => document.querySelector("button");
const press = () => act(() => button()?.click());
/** What the button controls, as a reader of the page finds it. */
const list = () => document.getElementById(button()?.getAttribute("aria-controls") ?? "");

describe("PickField", () => {
  it("says its label and what is chosen, and what describes it", () => {
    draw();
    expect([button()?.textContent, button()?.getAttribute("aria-describedby")]).toEqual([
      "Fruit: Pear",
      "why",
    ]);
  });

  it("opens the list it names, and closes it when pressed again", () => {
    draw();
    const seen = [list()?.textContent];
    press();
    seen.push(list()?.textContent);
    press();
    seen.push(list()?.textContent);
    expect(seen).toEqual([undefined, "the list", undefined]);
  });

  it("shows no list while it can't be used", () => {
    const render = draw();
    press();
    render(true);
    expect(document.body.textContent).not.toContain("the list");
  });
});
