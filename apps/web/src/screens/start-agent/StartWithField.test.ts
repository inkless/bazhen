// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import type { ReadLaunchers } from "../../subjects/launchers.ts";
import { listedLauncher } from "../agent/agent.fixture.ts";
import { choices, choiceWords, openSelect, press, selectButton } from "../select.fixture.ts";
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
  harnesses: [],
  problem: null,
};

const LABEL = "Start with";
const focused = () => choices().findIndex((row) => row === document.activeElement);
/** Which choices a line is drawn over. */
const lines = () => choices().map((row) => row.classList.contains("select-item-under-line"));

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
  const offered = startsWith(read);
  const startWith = offered[at];
  if (startWith === undefined) throw new Error(`no choice ${at}`);
  const chosen: string[] = [];
  const heard: string[] = [];
  const field = createElement(StartWithField, {
    choices: offered,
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
  it("says what will start while closed, also with no launcher", async () => {
    draw(0, { status: "ready", launchers: [], harnesses: [], problem: null });
    const closed = [selectButton(LABEL)?.textContent, choices().length];
    await openSelect(LABEL);
    expect([closed, lines()]).toEqual([
      ["Start with: Claude Code", 0],
      [false, false, false],
    ]);
  });

  it("lists the harnesses, then under a line each launcher with what it runs or why it can't", async () => {
    draw();
    await openSelect(LABEL);
    expect([choiceWords(), lines()]).toEqual([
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

  it("opens with focus on what is chosen, and moves it with the arrows", async () => {
    draw(3);
    await openSelect(LABEL);
    const at = [focused()];
    for (const name of ["ArrowUp", "ArrowDown", "ArrowDown"]) {
      key(name);
      at.push(focused());
    }
    expect(at).toEqual([3, 2, 3, 4]);
  });

  it("chooses the row pressed, closes, and gives focus back", async () => {
    const { chosen } = draw();
    await openSelect(LABEL);
    await press(choices()[3]);
    expect([chosen, choices().length, document.activeElement === selectButton(LABEL)]).toEqual([
      ["gateway"],
      0,
      true,
    ]);
  });

  it("chooses nothing by the row of one that can't be used, and stays open", async () => {
    const { chosen } = draw();
    await openSelect(LABEL);
    await press(choices()[4]);
    expect([chosen, choices().length]).toEqual([[], 5]);
  });

  it("closes on Escape, which goes no further", async () => {
    const { heard } = draw();
    await openSelect(LABEL);
    key("Escape");
    await press(undefined);
    expect([choices().length, heard, document.activeElement === selectButton(LABEL)]).toEqual([
      0,
      [],
      true,
    ]);
  });
});
