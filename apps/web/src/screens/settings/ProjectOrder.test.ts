// @vitest-environment happy-dom
import { act, createElement } from "react";
import { type Root, createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeHost } from "../../host/host.fixture.ts";
import { HostContext } from "../../host/hooks.ts";
import { NewProjectContext } from "../../shell/new-project.ts";
import { HOME, type Listed, NONE_ID, rowsBody } from "../../shell/projects.fixture.ts";
import { fakeSubjects, wireId } from "../../subjects/subjects.fixture.ts";
import { ProjectOrder } from "./ProjectOrder.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roots: Root[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) act(() => root.unmount());
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

const LARK: Listed = [1, "lark"];
const FERN: Listed = [2, "fern"];
const WREN: Listed = [3, "wren"];
const DONE = { projectId: wireId("proj", 1), name: "", folder: "", eventIds: [1] };

/** Answers each move with the next of `answers`, and anything else as done. */
const answering =
  (...answers: unknown[]) =>
  (path: string) =>
    path.endsWith("/move") ? answers.shift() : DONE;

/** The part of Settings over `listed`, null for a read that fails, each action answered by `answer`. */
function open(listed: readonly Listed[] | null, answer: (path: string) => unknown = () => DONE) {
  const fake = fakeSubjects(answer);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  roots.push(root);
  let asked = 0;
  const asks = {
    value: () => {
      asked++;
    },
  };
  const part = createElement(NewProjectContext, asks, createElement(ProjectOrder));
  const page = createElement(fake.Provide, null, part);
  act(() => root.render(createElement(HostContext, { value: fakeHost().host }, page)));
  const show = (...now: readonly Listed[]) => act(() => fake.view(1, rowsBody(now)));
  if (listed === null) act(() => fake.gone(1, "unknown_view"));
  else show(...listed);
  const moves = () =>
    fake.sent.flatMap((s) => (s.type === "act" ? [[s.path.split("/")[3], s.body]] : []));
  const acts = () => fake.sent.flatMap((s) => (s.type === "act" ? [s.path] : []));
  return { show, moves, acts, opened: () => asked };
}

/** As `open`, with the list being reordered. */
async function reorder(...asked: Parameters<typeof open>) {
  const page = open(...asked);
  await pressWords("Reorder");
  return page;
}

const rows = () => [...document.querySelectorAll<HTMLElement>("ol > li")];
const names = () => rows().map((row) => row.querySelector(".project-order-name")?.textContent);
const button = (label: string) =>
  document.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
const press = (label: string) =>
  act(async () => {
    button(label)?.focus();
    button(label)?.click();
  });
const worded = (words: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === words);
const pressWords = (words: string) =>
  act(async () => {
    worded(words)?.focus();
    worded(words)?.click();
  });
const title = () => document.querySelector("[role=dialog] h2")?.textContent;
/** What each button of the part is called. */
const labels = () =>
  [...document.querySelectorAll("section button")].map(
    (b) => b.getAttribute("aria-label") ?? b.textContent,
  );
const focused = () => document.activeElement?.getAttribute("aria-label");
const said = (role: string) => document.querySelector(`[role=${role}]`)?.textContent;

/** Drags the handle of the row at `from`, each row 10 px tall, to `y`, and ends with `end`. */
function drag(from: number, y: number, end: "pointerup" | "pointercancel") {
  for (const [at, row] of rows().entries()) {
    vi.spyOn(row, "getBoundingClientRect").mockReturnValue(new DOMRect(0, at * 10, 100, 10));
  }
  const handle = rows()[from]?.querySelector<HTMLElement>(".project-order-handle");
  const point = (type: string, clientY: number) =>
    act(async () => {
      const init = { pointerId: 1, button: 0, clientY, bubbles: true, cancelable: true };
      handle?.dispatchEvent(new PointerEvent(type, init));
    });
  return (async () => {
    await point("pointerdown", from * 10 + 5);
    await point("pointermove", y);
    const landing = rows().map((row) => row.dataset.landing);
    await point(end, y);
    return landing;
  })();
}

describe("the projects in Settings", () => {
  it("moves one up or down at once, before the daemon's list says so, and keeps to it", async () => {
    const { show, moves } = await reorder([LARK, FERN, WREN]);
    await press("Move wren up");
    await press("Move wren up");
    await press("Move lark down");
    const seen = names();
    show(WREN, FERN, LARK);
    expect([seen, names(), moves()]).toEqual([
      ["wren", "fern", "lark", "No project"],
      ["wren", "fern", "lark", "No project"],
      [
        [wireId("proj", 3), { before: wireId("proj", 2) }],
        [wireId("proj", 3), { before: wireId("proj", 1) }],
        [wireId("proj", 1), { before: NONE_ID }],
      ],
    ]);
  });

  it("follows another device's order once its own moves are done", async () => {
    const { show } = await reorder([LARK, FERN, WREN]);
    await press("Move wren up");
    show(FERN, LARK, WREN);
    expect(names()).toEqual(["fern", "lark", "wren", "No project"]);
  });

  it("keeps focus on the project moved, on its other button at either end, and says its place", async () => {
    await reorder([LARK, FERN, WREN]);
    await press("Move wren up");
    const seen = [focused(), said("status")];
    await press("Move wren up");
    seen.push(focused(), said("status"));
    expect(seen).toEqual([
      "Move wren up",
      "wren: place 2 of 4.",
      "Move wren down",
      "wren: place 1 of 4.",
    ]);
  });

  it("follows the project moved last, and never takes focus back from elsewhere", async () => {
    const { show } = await reorder([LARK, FERN, WREN]);
    await press("Move lark down");
    await press("Move wren up");
    const seen = [focused()];
    show(WREN, FERN, LARK);
    seen.push(focused());
    button("Move fern up")?.focus();
    show(FERN, LARK, WREN);
    show(LARK, WREN, FERN);
    expect([...seen, focused()]).toEqual(["Move wren up", "Move wren down", "Move fern up"]);
  });

  it("puts one back that the daemon refused to move, and says why", async () => {
    const problem = { code: "not_found", message: "no such project" };
    const refuse = () => Promise.reject(Object.assign(new Error(problem.message), { problem }));
    await reorder([LARK, FERN], refuse);
    await press("Move fern up");
    expect([names(), said("alert"), focused()]).toEqual([
      ["lark", "fern", "No project"],
      "fern: Couldn't move it. no such project",
      "Move fern up",
    ]);
  });

  it("no longer says why one wasn't moved once a later move of it is done", async () => {
    const first = Promise.withResolvers<unknown>();
    await reorder([LARK, FERN, WREN], answering(first.promise, DONE));
    await press("Move wren up");
    await press("Move wren up");
    await act(async () => first.reject(new Error("the daemon is away")));
    expect([names(), said("alert")]).toEqual([["wren", "lark", "fern", "No project"], undefined]);
  });

  it("moves one dragged by its handle to where it is let go, shown as it goes", async () => {
    const { moves } = await reorder([LARK, FERN, WREN]);
    const landing = await drag(0, 26, "pointerup");
    expect([landing, names(), moves()]).toEqual([
      [undefined, undefined, "after", undefined],
      ["fern", "wren", "lark", "No project"],
      [[wireId("proj", 1), { before: NONE_ID }]],
    ]);
  });

  it("moves nothing for a drag given up, or let go where it began", async () => {
    const { moves } = await reorder([LARK, FERN, WREN]);
    await drag(2, 2, "pointercancel");
    await drag(1, 14, "pointerup");
    expect([names(), moves()]).toEqual([["lark", "fern", "wren", "No project"], []]);
  });

  it("moves No project as it moves the others", async () => {
    const { moves } = await reorder([LARK, FERN]);
    await press("Move No project up");
    expect([names(), said("status"), moves()]).toEqual([
      ["lark", "No project", "fern"],
      "No project: place 2 of 3.",
      [[NONE_ID, { before: wireId("proj", 2) }]],
    ]);
  });

  it("has an Edit for each project but No project, and the arrows in their place while reordering", async () => {
    open([LARK, FERN]);
    const seen = [labels()];
    await pressWords("Reorder");
    seen.push(labels());
    const kept = document.activeElement?.textContent;
    await pressWords("Done");
    seen.push(labels());
    const list = ["Reorder", "New project", "Edit lark", "Edit fern"];
    const moves = ["lark", "fern", "No project"].flatMap((n) => [`Move ${n} up`, `Move ${n} down`]);
    expect([seen, kept]).toEqual([[list, ["Done", ...moves], list], "Done"]);
  });

  it("draws the home folder as ~", () => {
    open([
      [1, "lark", `${HOME}/src/lark`],
      [2, "fern", `${HOME}more/fern`],
      [3, "wren", HOME],
    ]);
    const folders = rows().map((row) => row.querySelector(".project-order-folder")?.textContent);
    expect(folders).toEqual([
      "~/src/lark",
      `${HOME}more/fern`,
      "~",
      "Agents in none of your projects",
    ]);
  });

  it("opens a project's window from its Edit, afresh each time", async () => {
    open([LARK, FERN]);
    await press("Edit fern");
    const first = title();
    await pressWords("Cancel");
    await press("Edit lark");
    expect([first, title()]).toEqual(["Edit fern", "Edit lark"]);
  });

  it("puts focus on its heading once a project is forgotten, as its Edit goes too", async () => {
    const { acts } = open([LARK, FERN]);
    await press("Edit fern");
    await pressWords("Forget project…");
    await pressWords("Forget project");
    expect([acts(), document.querySelector("[role=dialog]"), document.activeElement?.id]).toEqual([
      [`/v1/projects/${wireId("proj", 2)}/forget`],
      null,
      "projects-heading",
    ]);
  });

  it("says what a project is where there is none, and opens the form for one", async () => {
    const { opened } = open([]);
    const text = document.querySelector("section p")?.textContent;
    await act(async () => document.querySelector<HTMLElement>("section button")?.click());
    expect([text, rows().length, opened()]).toEqual([
      "A project is a name and a folder. Agents started in that folder are in it.",
      0,
      1,
    ]);
  });

  it("says why the projects can't be shown, and not that there are none", () => {
    open(null);
    expect([said("alert"), document.querySelectorAll("section p").length]).toEqual([
      expect.stringMatching(/^Your projects can't be shown: /),
      1,
    ]);
  });
});

/** What the part says of the first nine's keys, drawn afresh. */
function keysHint() {
  document.body.replaceChildren();
  open([LARK]);
  const lines = [...document.querySelectorAll("section p")].map((p) => p.textContent);
  return lines.find((text) => text?.includes("The first nine"));
}

it("names the keys the first nine have, those of Linux's desktop window first", () => {
  const agent = vi.spyOn(navigator, "userAgent", "get");
  agent.mockReturnValue("Mozilla/5.0 (X11; Linux x86_64)");
  const tab = keysHint();
  agent.mockReturnValue("Mozilla/5.0 (X11; Linux x86_64) Electron/40.0.0");
  expect([tab, keysHint()]).toEqual([
    expect.stringContaining("Ctrl+Shift+1"),
    expect.stringMatching(/Alt\+1.*Alt\+9/),
  ]);
});
