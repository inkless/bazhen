// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vitest";
import { ProjectList } from "./ProjectList.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const named = (...names: string[]) => names.map((name) => ({ id: `id of ${name}`, name }));
const PROJECTS = named("lark", "Fern", "fernhill");

/** The list, and the names of the projects chosen in it. */
function draw(projects = PROJECTS) {
  const chosen: string[] = [];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const onChoose = ({ name }: { name: string }) => void chosen.push(name);
  const props = { projects, current: "id of lark", onChoose, isFilterFocused: true };
  act(() => root.render(createElement(ProjectList, props)));
  return chosen;
}

/** The words of the row that has focus, or that the filter has it. */
const focused = () =>
  document.activeElement instanceof HTMLInputElement
    ? "the filter"
    : document.activeElement?.textContent;

/** Presses `key` where focus is, and answers what has it after. */
function press(key: string, held: KeyboardEventInit = {}) {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...held });
  act(() => void document.activeElement?.dispatchEvent(event));
  return focused();
}

/** Types `text` in the filter, and answers the names left. */
function filter(text: string) {
  act(() => {
    const field = document.querySelector("input");
    const own = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
    own?.set?.call(field, text);
    field?.dispatchEvent(new Event("input", { bubbles: true }));
  });
  return [...document.querySelectorAll(".project-row")].map((row) => row.textContent);
}

/** Presses Enter in the filter. */
const enter = () => act(() => document.querySelector("form")?.requestSubmit());

it("steps by the arrows from the filter to the projects and back, stopping at either end", () => {
  draw();
  const down = Array.from({ length: 4 }, () => press("ArrowDown"));
  const up = Array.from({ length: 4 }, () => press("ArrowUp"));
  expect([down, up]).toEqual([
    ["lark", "Fern", "fernhill", "fernhill"],
    ["Fern", "lark", "the filter", "the filter"],
  ]);
});

it("leaves an arrow with a key held to the filter, which selects by it", () => {
  draw();
  expect(press("ArrowDown", { shiftKey: true })).toBe("the filter");
});

it("chooses the first of those found on Enter, and nothing where none is", () => {
  const chosen = draw();
  expect(filter(" FERN ")).toEqual(["Fern", "fernhill"]);
  enter();
  expect(filter("moss")).toEqual([]);
  enter();
  expect(chosen).toEqual(["Fern"]);
});

it("finds a project by its name without the dash or by its parts, the one named so first", () => {
  draw(named("old-lark-web", "lark-web"));
  expect(["larkweb", "lark web", "web old"].map(filter)).toEqual([
    ["lark-web", "old-lark-web"],
    ["lark-web", "old-lark-web"],
    ["old-lark-web"],
  ]);
});
