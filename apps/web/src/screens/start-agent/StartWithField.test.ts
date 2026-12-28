// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { ReadLaunchers } from "../../subjects/launchers.ts";
import { listedLauncher } from "../agent/agent.fixture.ts";
import { startsWith } from "./start-with.ts";
import { StartWithField } from "./StartWithField.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
});

const WHY = "old-wrapper isn't on the PATH agents start with";
const READ: ReadLaunchers = {
  status: "ready",
  launchers: [
    listedLauncher({ name: "gateway", harness: "codex" }),
    listedLauncher({ name: "old", problem: WHY }),
  ],
  problem: null,
};

const button = () => document.querySelector<HTMLButtonElement>("[aria-expanded]");
const rows = () => [...document.querySelectorAll<HTMLButtonElement>("li > button")];
const toggle = () => act(() => button()?.click());
const focused = () => rows().findIndex((row) => row === document.activeElement);

/** Presses `name` where focus is. */
const key = (name: string) =>
  act(() => {
    const event = new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true });
    document.activeElement?.dispatchEvent(event);
  });

/** The field with row `at` chosen, in a page that hears what the field lets by. */
function draw(at = 0, read = READ) {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  const choices = startsWith(read);
  const startWith = choices[at];
  if (startWith === undefined) throw new Error(`no choice ${at}`);
  const chosen: string[] = [];
  const heard: string[] = [];
  const field = createElement(StartWithField, {
    choices,
    startWith,
    read,
    isDisabled: false,
    onChoose: ({ name }) => void chosen.push(name),
  });
  const page = createElement("div", { onKeyDown: (event) => void heard.push(event.key) }, field);
  act(() => root.render(page));
  return { chosen, heard };
}

describe("StartWithField", () => {
  it("says what will start while closed, also with no launcher", () => {
    draw(0, { status: "ready", launchers: [], problem: null });
    const closed = [button()?.textContent, rows().length];
    toggle();
    const lines = [...document.querySelectorAll("li")].filter((row) => row.className !== "");
    expect([closed, rows().length, lines]).toEqual([["Start with: Claude Code", 0], 3, []]);
  });

  it("lists the harnesses, then under a line each launcher with what it runs or why it can't", () => {
    draw();
    toggle();
    const said = rows().map((row) => [...row.querySelectorAll("span")].map((e) => e.textContent));
    const lines = [...document.querySelectorAll("li")].map((row) => row.className !== "");
    expect([said, lines]).toEqual([
      [
        ["Claude Code"],
        ["Codex"],
        ["opencode"],
        ["gateway", "Codex"],
        ["old", `Can't be used: ${WHY}.`],
      ],
      [false, false, false, true, false],
    ]);
  });

  it("opens with focus on what is chosen, and moves it with the arrows", () => {
    draw(3);
    toggle();
    const at = [focused()];
    for (const name of ["ArrowUp", "ArrowDown", "ArrowDown"]) {
      key(name);
      at.push(focused());
    }
    expect(at).toEqual([3, 2, 3, 4]);
  });

  it("chooses the row pressed, closes, and gives focus back", () => {
    const { chosen } = draw();
    toggle();
    act(() => rows()[3]?.click());
    expect([chosen, rows().length, document.activeElement === button()]).toEqual([
      ["gateway"],
      0,
      true,
    ]);
  });

  it("chooses nothing by the row of one that can't be used, and stays open", () => {
    const { chosen } = draw();
    toggle();
    act(() => rows()[4]?.click());
    expect([chosen, rows().length]).toEqual([[], 5]);
  });

  it("closes on Escape, which goes no further", () => {
    const { heard } = draw();
    toggle();
    key("Escape");
    expect([rows().length, heard, document.activeElement === button()]).toEqual([0, [], true]);
  });
});
