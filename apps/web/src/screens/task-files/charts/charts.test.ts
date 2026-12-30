// @vitest-environment happy-dom
import { treeRoom } from "@bazhen/web-ui/page-tree.fixture.ts";
import { type ReactElement, act, createElement } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { NOW } from "../../fleet/fleet.fixture.ts";
import { MOST_OF_A_PAGE } from "../../../subjects/task-files.ts";
import { mounted } from "../../needs-you/needs.fixture.ts";
import { NotebookChoicesProvider, useNotebookChoices } from "../../notebook/choices.tsx";
import { Told } from "../../presets/Told.tsx";
import { settle } from "../../tasks/forms.fixture.ts";
import { TaskPage } from "../../tasks/TaskPage.tsx";
import { noteRow, readTask } from "../../tasks/tasks.fixture.ts";
import { NotebookFileScreen } from "../NotebookFileScreen.tsx";
import { ASKING, ASKS, fileAt, shelving } from "../task-files.fixture.ts";
import { type Does, drawing, meansOf } from "./charts.fixture.ts";
import { MeansContext } from "./charts.ts";
import type { Means } from "./closed.ts";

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
async function shown(screen: ReactElement, does: Does = drawing, files = FILES) {
  const { means, seen } = meansOf(does);
  const { element, render } = mount(files);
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

const HTML = shelving([fileAt("a.html")], {
  "a.html": '<h1>Hi</h1><pre class="mermaid">pie one</pre><pre class="mermaid">pie two</pre>',
});

const HTML_FILE = createElement(NotebookFileScreen, {
  path: "tasks/LK-214/a.html",
  size: "large",
  now: NOW,
});

it("a web page has its charts drawn, for its own width, and stands once all are", async () => {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(700);
  const { element, seen } = await shown(HTML_FILE, drawing, HTML);
  const html = () => element.querySelector("iframe[srcdoc]")?.getAttribute("srcdoc");
  await expect.poll(html).toBeTypeOf("string");
  expect(seen.asked.map(({ text, room }) => [text, room])).toEqual([
    ["pie one", 652],
    ["pie two", 652],
  ]);
  expect(html()?.match(/src="data:image\/svg\+xml;base64,/g)).toHaveLength(2);
  expect(html()).not.toContain("mermaid");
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

it("a web page isn't shown without its charts while they are drawn", async () => {
  const waits: ((library: string) => void)[] = [];
  const { means } = meansOf();
  const slow = { ...means, library: () => new Promise<string>((done) => void waits.push(done)) };
  const { element, render } = mount(HTML);
  render(createElement(MeansContext, { value: slow }, HTML_FILE));
  await settle();
  await act(() => vi.dynamicImportSettled());
  await settle();
  expect(waits).toHaveLength(1);
  expect(element.querySelector("iframe[srcdoc]")).toBeNull();
  for (const come of waits) come("library");
  await expect.poll(() => element.querySelector("iframe[srcdoc]")).not.toBeNull();
});

const onlyOne: Does = (ask) => (ask.text === "pie one" ? drawing(ask) : null);

/** Means that draw the chart `pie one` and never end with another, and whose time is up when `pass` says so. */
function endless() {
  const { means, seen } = meansOf(onlyOne);
  const limits = new Map<number, () => void>();
  const timed: Means = {
    ...means,
    open: (heard) => means.open((said) => said !== null && heard(said)),
    after: (ms, go) => {
      limits.set(ms, go);
      return () => {};
    },
  };
  return { timed, seen, pass: (ms: number) => limits.get(ms)?.() };
}

it("a web page stands after 5 seconds, with the charts that are drawn by then", async () => {
  const { timed, seen, pass } = endless();
  const text = ["one", "two", "three"].map((name) => `<pre class="mermaid">pie ${name}</pre>`);
  const { element, render } = mount(shelving([fileAt("a.html")], { "a.html": text.join("") }));
  render(createElement(MeansContext, { value: timed }, HTML_FILE));
  await settle();
  await act(() => vi.dynamicImportSettled());
  await expect.poll(() => seen.asked).toHaveLength(2);
  const html = () => element.querySelector("iframe[srcdoc]")?.getAttribute("srcdoc");
  expect(html()).toBeUndefined();
  const freed = vi.spyOn(URL, "revokeObjectURL");
  await act(async () => pass(5_000));
  await expect.poll(html).toBeTypeOf("string");
  const page = new DOMParser().parseFromString(String(html()), "text/html");
  expect(page.querySelectorAll("figure img")).toHaveLength(1);
  const why = "The page's charts took too long to draw, so this is its text.";
  expect([...page.querySelectorAll("p")].map((p) => p.textContent)).toEqual([why, why]);
  const left = [...page.querySelectorAll("pre.mermaid")].map((pre) => pre.textContent);
  expect(left).toEqual(["pie two", "pie three"]);
  // What still draws is taken away, and nothing is begun any more.
  expect([seen.opened, seen.closed, seen.asked.length]).toEqual([1, 1, 2]);
  expect(freed).not.toHaveBeenCalled();
});

/** The web page whose library is on its way as its time runs out, and what brings it or says that it failed. */
async function late() {
  const { means, seen } = meansOf();
  const waits: PromiseWithResolvers<string>[] = [];
  const limits: (() => void)[] = [];
  const slow: Means = {
    ...means,
    library: () => {
      const wait = Promise.withResolvers<string>();
      waits.push(wait);
      return wait.promise;
    },
    after: (ms, go) => {
      if (ms === 5_000) limits.push(go);
      return () => {};
    },
  };
  const { element, render } = mount(HTML);
  render(createElement(MeansContext, { value: slow }, HTML_FILE));
  await settle();
  await act(() => vi.dynamicImportSettled());
  await expect.poll(() => waits).toHaveLength(1);
  const drawnIn = () => {
    const html = element.querySelector("iframe[srcdoc]")?.getAttribute("srcdoc");
    return html?.match(/src="data:image\/svg\+xml;base64,/g)?.length ?? html?.includes("too long");
  };
  await act(async () => limits[0]?.());
  await expect.poll(drawnIn).toBe(true);
  return { drawnIn, waits, limits, seen };
}

it("a web page whose library comes late stands as text, and is drawn once more when it has come", async () => {
  const { drawnIn, waits, limits, seen } = await late();
  await act(async () => waits[0]?.resolve("library"));
  await expect.poll(drawnIn).toBe(2);
  // It is read once, and has the same time again.
  expect([waits.length, limits.length, seen.asked.length]).toEqual([1, 2, 2]);
});

it("a web page whose library never comes stays as it stands", async () => {
  const { drawnIn, waits, limits } = await late();
  await act(async () => waits[0]?.reject(new Error("away")));
  await settle();
  expect([drawnIn(), waits.length, limits.length]).toEqual([true, 1, 1]);
});

/** What the daemon answers of `files`, whose one web page asks what `ASKING` does. */
const asking =
  (files: () => ReturnType<typeof fileAt>[], texts: Record<string, string>) => (path: string) =>
    path.includes("/notebook-decisions/")
      ? { ...ASKS, address: "tasks/LK-214/a.html" }
      : shelving(files(), texts)(path);

it("a web page keeps what it asks beside its charts, and stands while files are added", async () => {
  const takeRoom = treeRoom();
  const texts = { "a.html": `${ASKING}<pre class="mermaid">pie one</pre>`, "b.txt": "b" };
  let files = [fileAt("a.html")];
  const { element, fake, render } = mount(asking(() => files, texts));
  render(createElement(MeansContext, { value: meansOf().means }, HTML_FILE));
  await settle();
  await act(() => vi.dynamicImportSettled());
  const frame = () => element.querySelector("iframe[srcdoc]");
  await expect.poll(() => frame()?.getAttribute("srcdoc")).toContain("data:image/svg+xml");
  const before = frame();
  expect(
    before?.getAttribute("srcdoc")?.match(/aria-label="Decision \d: answer it"/g),
  ).toHaveLength(3);
  files = [...files, fileAt("b.txt")];
  act(() => fake.up());
  await settle();
  const names = [...element.querySelectorAll(".page-tree-name")].map((one) => one.textContent);
  expect(names).toContain("b.txt");
  // A page made anew would be written in tasks of its own.
  await act(() => new Promise((done) => setTimeout(done, 100)));
  expect(frame()).toBe(before);
  takeRoom();
});

it("a web page that can't be read with its charts stands with their text", async () => {
  // As much as a page may carry, to which nothing can be added.
  const text = '<pre class="mermaid">pie one</pre>';
  const files = shelving([fileAt("a.html")], {
    "a.html": `<p title="${"x".repeat(MOST_OF_A_PAGE - 200)}"></p>${text}`,
  });
  const { element, texts } = await shown(HTML_FILE, drawing, files);
  const html = () => element.querySelector("iframe[srcdoc]")?.getAttribute("srcdoc");
  await expect.poll(texts).toEqual(["pie one"]);
  await expect.poll(() => html()?.includes(text)).toBe(true);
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
