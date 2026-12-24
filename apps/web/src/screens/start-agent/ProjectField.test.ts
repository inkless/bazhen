// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { type ProjectChoice, ProjectField } from "./ProjectField.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const CHOICES: readonly ProjectChoice[] = [
  { id: "lark", name: "lark", note: "No live agent", isOff: true },
  { id: "larch", name: "larch", note: "1 agent running" },
  { id: "fern", name: "fern", note: "2 agents running" },
  { id: "new", name: "New project", note: "", isNew: true },
];

const button = () => document.querySelector<HTMLButtonElement>("[aria-expanded]");
const filterField = () => document.querySelector<HTMLInputElement>("input");
const rows = () => [...document.querySelectorAll<HTMLButtonElement>("li > button")];

const toggle = () => act(() => button()?.click());
const filter = (text: string) =>
  act(() => {
    const input = filterField();
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(HTMLInputElement.prototype, "value", text, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });

/** The field in a form, and what a person does with it. */
function draw() {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const chosen: string[] = [];
  /** What reached the page around the field. */
  const heard: string[] = [];
  const field = createElement(ProjectField, {
    choices: CHOICES,
    currentId: "fern",
    label: "fern",
    describedBy: undefined,
    isDisabled: false,
    onChoose: ({ id }) => void chosen.push(id),
  });
  const page = createElement("div", { onKeyDown: (event) => void heard.push(event.key) }, field);
  act(() => root.render(page));
  const key = (name: string) =>
    act(() => {
      const event = new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true });
      filterField()?.dispatchEvent(event);
      if (event.defaultPrevented) heard.push(`${name} stopped`);
    });
  return { chosen, heard, key };
}

describe("ProjectField", () => {
  it("says whether its list is open, and moves focus into the filter", () => {
    draw();
    const before = button()?.getAttribute("aria-expanded");
    toggle();
    expect([
      before,
      button()?.getAttribute("aria-expanded"),
      document.activeElement === filterField(),
    ]).toEqual(["false", "true", true]);
  });

  it("chooses the row pressed, closes, and gives focus back; one that is off does nothing", () => {
    const { chosen } = draw();
    toggle();
    act(() => rows()[0]?.click());
    const open = rows().length;
    act(() => rows()[1]?.click());
    expect([open, chosen, rows().length, document.activeElement === button()]).toEqual([
      4,
      ["larch"],
      0,
      true,
    ]);
  });

  it("chooses the first found that isn't off on Enter, and keeps Enter from the form", () => {
    const { chosen, heard, key } = draw();
    toggle();
    filter("LAR");
    const found = rows().length;
    key("Enter");
    expect([found, chosen, heard]).toEqual([3, ["larch"], ["Enter", "Enter stopped"]]);
  });

  it("offers a new project whatever the filter says, and never picks it on Enter", () => {
    const { chosen, key } = draw();
    toggle();
    filter("new");
    const offered = rows().map((row) => row.textContent.trim());
    key("Enter");
    expect([offered, chosen]).toEqual([["New project"], []]);
  });

  it("closes on Escape, which goes no further", () => {
    const { heard, key } = draw();
    toggle();
    key("Escape");
    expect([rows().length, heard, document.activeElement === button()]).toEqual([0, [], true]);
  });

  it("starts with no filter each time it opens", () => {
    draw();
    toggle();
    filter("fern");
    const found = rows().length;
    toggle();
    toggle();
    expect([found, filterField()?.value, rows().length]).toEqual([2, "", 4]);
  });
});
