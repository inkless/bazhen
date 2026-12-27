// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { aProject, noProject } from "../../shell/projects.fixture.ts";
import { ProjectField } from "./ProjectField.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const CHOICES = [
  aProject("lark", [1]),
  aProject("larch"),
  noProject([4]),
  aProject("fern", [2, 3]),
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
function draw(choices = CHOICES) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const chosen: string[] = [];
  /** What reached the page around the field. */
  const heard: string[] = [];
  const field = createElement(ProjectField, {
    choices,
    current: choices.at(-1),
    isDisabled: false,
    onChoose: ({ name }) => void chosen.push(name),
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

  it("lists the projects and No project in the order given, with what choosing each means", () => {
    draw();
    toggle();
    expect(
      rows().map((row) => [...row.querySelectorAll("span")].map((e) => e.textContent)),
    ).toEqual(
      [
        ["lark", "1 agent"],
        ["larch", "No agents running"],
        ["No project", "Pick a directory"],
        ["fern", "2 agents"],
      ].map((texts) => expect.arrayContaining(texts)),
    );
  });

  it("chooses the row pressed, closes, and gives focus back", () => {
    const { chosen } = draw();
    toggle();
    act(() => rows()[1]?.click());
    expect([chosen, rows().length, document.activeElement === button()]).toEqual([
      ["larch"],
      0,
      true,
    ]);
  });

  it("chooses the first found on Enter, and keeps Enter from the form", () => {
    const { chosen, heard, key } = draw();
    toggle();
    filter("LAR");
    const found = rows().length;
    key("Enter");
    expect([found, chosen, heard]).toEqual([2, ["lark"], ["Enter", "Enter stopped"]]);
  });

  it("chooses the project named so on Enter, its dash left out, before others that have the name", () => {
    const { chosen, key } = draw([aProject("old-lark-web"), aProject("lark-web")]);
    toggle();
    filter("larkweb");
    const found = rows().length;
    key("Enter");
    expect([found, chosen]).toEqual([2, ["lark-web"]]);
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
    expect([found, filterField()?.value, rows().length]).toEqual([1, "", 4]);
  });
});
