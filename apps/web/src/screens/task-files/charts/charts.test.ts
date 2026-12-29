// @vitest-environment happy-dom
import { type ReactElement, act, createElement } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { NOW } from "../../fleet/fleet.fixture.ts";
import { mounted } from "../../needs-you/needs.fixture.ts";
import { NotebookChoicesProvider, useNotebookChoices } from "../../notebook/choices.tsx";
import { Told } from "../../presets/Told.tsx";
import { settle } from "../../tasks/forms.fixture.ts";
import { TaskPage } from "../../tasks/TaskPage.tsx";
import { noteRow, readTask } from "../../tasks/tasks.fixture.ts";
import { NotebookFileScreen } from "../NotebookFileScreen.tsx";
import { fileAt, shelving } from "../task-files.fixture.ts";
import { type Does, drawing, meansOf } from "./charts.fixture.ts";
import { MeansContext } from "./charts.ts";

const { mount, unmount } = mounted();
beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(700);
});
afterEach(() => {
  unmount();
  vi.restoreAllMocks();
  window.history.replaceState(null, "", "/");
});

const chart = (name: string) => `Words.\n\n\`\`\`mermaid\npie ${name}\n\`\`\`\n`;
const FILES = shelving([fileAt("a.md")], { "a.md": chart("one") });
const FILE = createElement(NotebookFileScreen, {
  path: "tasks/LK-214/a.md",
  size: "large",
  now: NOW,
});

/** `screen` where charts are drawn as `does` says. */
async function shown(screen: ReactElement, does: Does = drawing) {
  const { means, seen } = meansOf(does);
  const { element, render } = mount(FILES);
  render(createElement(MeansContext, { value: means }, screen));
  await settle();
  await act(() => vi.dynamicImportSettled());
  await settle();
  return { element, seen, texts: () => seen.asked.map(({ text }) => text) };
}

it("a file of the notebook has its charts drawn", async () => {
  const { element, texts } = await shown(FILE);
  expect([texts(), element.querySelectorAll(".chart img").length]).toEqual([["pie one"], 1]);
});

it("a task's brief and notes have theirs drawn, all in one closed place", async () => {
  const task = readTask({
    card: { brief: chart("brief") },
    notes: [{ ...noteRow(1), text: chart("note") }],
  });
  const { element, texts, seen } = await shown(
    createElement(TaskPage, { task, size: "large", now: NOW }),
  );
  expect(texts().toSorted()).toEqual(["pie brief", "pie note"]);
  expect([element.querySelectorAll(".chart img").length, seen.opened]).toEqual([2, 1]);
  // Each is the first of its text, and one alone is opened.
  act(() => element.querySelector<HTMLElement>(".chart-picture")?.click());
  expect(document.querySelectorAll('[role="dialog"]')).toHaveLength(1);
});

it("what an agent is told has its charts drawn, but not one with a part Bazhen fills in", async () => {
  const { element, texts } = await shown(
    createElement(Told, {
      pieces: [
        { kind: "words", text: `${chart("told")}\n\`\`\`mermaid\npie ` },
        { kind: "filled", with: "name" },
        { kind: "words", text: "\n```\n" },
      ],
    }),
  );
  expect(texts()).toEqual(["pie told"]);
  expect(element.querySelector(".md > pre")?.textContent).toBe("pie the agent's name");
});

/** Keeps the place 500 down the file, as one that was left there does. */
function LeftAt() {
  const { leaveAt } = useNotebookChoices();
  return createElement("button", { onClick: () => leaveAt("tasks/LK-214/a.md", 500) });
}

it("a file come back to is scrolled to its place only once its charts are drawn", async () => {
  const scrolledTo = vi.spyOn(Element.prototype, "scrollTo").mockReturnValue(undefined);
  const waits: ((library: string) => void)[] = [];
  const { means } = meansOf();
  const slow = { ...means, library: () => new Promise<string>((done) => void waits.push(done)) };
  const { element, render } = mount(FILES);
  const at = (screen: ReactElement) =>
    render(
      createElement(
        MeansContext,
        { value: slow },
        createElement(NotebookChoicesProvider, null, screen),
      ),
    );
  at(createElement(LeftAt));
  act(() => element.querySelector("button")?.click());
  at(FILE);
  await settle();
  await act(() => vi.dynamicImportSettled());
  await settle();
  expect([element.querySelectorAll(".chart").length, scrolledTo.mock.calls]).toEqual([1, []]);
  for (const come of waits) come("library");
  await settle();
  await expect.poll(() => scrolledTo.mock.calls).toEqual([[0, 500]]);
  expect(element.querySelectorAll(".chart img")).toHaveLength(1);
});
