// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { aProject, noProject } from "../../shell/projects.fixture.ts";
import { choices, choiceWords, openSelect, press, selectButton } from "../select.fixture.ts";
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

const LABEL = "Project";
const button = () => selectButton(LABEL);
const filterField = () => document.querySelector<HTMLInputElement>("input");
const toggle = () => openSelect(LABEL);

const filter = (text: string) =>
  act(() => {
    const input = filterField();
    // Past React's own setter on the element, which would hide the change from it.
    Reflect.set(HTMLInputElement.prototype, "value", text, input);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });

/** The field in a form, and what a person does with it. */
function draw(projects = CHOICES) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const chosen: string[] = [];
  /** What reached the page around the field. */
  const heard: string[] = [];
  const field = createElement(ProjectField, {
    choices: projects,
    current: projects.at(-1),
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
  it("says whether its list is open, and moves focus into the filter", async () => {
    draw();
    const before = button()?.getAttribute("aria-expanded");
    await toggle();
    expect([
      before,
      button()?.getAttribute("aria-expanded"),
      document.activeElement === filterField(),
    ]).toEqual(["false", "true", true]);
  });

  it("lists the projects and No project in the order given, with what choosing each means", async () => {
    draw();
    await toggle();
    expect(choiceWords()).toEqual([
      ["lark", "1 agent"],
      ["larch", "No agents running"],
      ["No project", "Pick a directory"],
      ["fern", "2 agents"],
    ]);
  });

  it("chooses the row pressed, closes, and gives focus back", async () => {
    const { chosen } = draw();
    await toggle();
    await press(choices()[1]);
    expect([chosen, choices().length, document.activeElement === button()]).toEqual([
      ["larch"],
      0,
      true,
    ]);
  });

  it("chooses the first found on Enter, and keeps Enter from the form", async () => {
    const { chosen, heard, key } = draw();
    await toggle();
    filter("LAR");
    const found = choices().length;
    key("Enter");
    expect([found, chosen, heard]).toEqual([2, ["lark"], ["Enter stopped"]]);
  });

  it("chooses the project named so on Enter, its dash left out, before others that have the name", async () => {
    const { chosen, key } = draw([aProject("old-lark-web"), aProject("lark-web"), noProject()]);
    await toggle();
    filter("larkweb");
    const found = choices().length;
    key("Enter");
    expect([found, chosen]).toEqual([2, ["lark-web"]]);
  });

  it("closes on Escape, which goes no further", async () => {
    const { heard, key } = draw();
    await toggle();
    key("Escape");
    await press(undefined);
    expect([choices().length, heard, document.activeElement === button()]).toEqual([
      0,
      ["Escape stopped"],
      true,
    ]);
  });

  it("starts with no filter each time it opens", async () => {
    const { key } = draw();
    await toggle();
    filter("fern");
    const found = choices().length;
    key("Escape");
    await toggle();
    expect([found, filterField()?.value, choices().length]).toEqual([1, "", 4]);
  });
});
