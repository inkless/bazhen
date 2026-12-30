// @vitest-environment happy-dom
import { treeRoom } from "@bazhen/web-ui/page-tree.fixture.ts";
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { SizeClass } from "../../shell/Shell.tsx";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { type FolderFile, useFolder } from "../../subjects/task-files.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { eitherOf, fileAt, shelving } from "../task-files/task-files.fixture.ts";
import { settle } from "../tasks/forms.fixture.ts";
import { NOW } from "./agent.fixture.ts";
import { FilesInPlace, type FilesInPlaceProps } from "./FilesInPlace.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
let takeRoom: () => void;
beforeEach(() => {
  takeRoom = treeRoom();
});
afterEach(() => {
  unmount();
  takeRoom();
  window.history.replaceState(null, "", "/");
});

const ID = wireId("agent", 1);
const FOLDERS = { task: "tasks/LK-214", agent: "leads/lark" } as const;
const addressOf = (place: string) => `/agents/${ID}/files/${place}`;

/** Details with nothing but the files of a task and of the agent itself. */
function Details({ size }: { size: SizeClass }) {
  const task = useFolder({ of: "task", id: "LK-214" });
  const own = useFolder({ of: "agent", id: ID });
  const props: FilesInPlaceProps = {
    agentId: ID,
    folders: [
      { folder: { of: "task", id: "LK-214" }, name: "Keep the cart", ...task },
      { folder: { of: "agent", id: ID }, name: "@lark", ...own },
    ],
    size,
    now: NOW,
    children: "Details",
  };
  return createElement(FilesInPlace, props);
}

type Answer = (path: string) => unknown;

async function press(found: HTMLElement | null | undefined) {
  // happy-dom follows a link that is clicked within before React hears of the click.
  const at = found?.closest("a") ?? found;
  const click = new MouseEvent("click", { bubbles: true, cancelable: true, detail: 0 });
  act(() => void at?.dispatchEvent(click));
  await settle();
}

/** Details of the agent, the file at `place` of the notebook open in them. */
async function opened(place: string, answer: Answer, size: SizeClass = "large") {
  window.history.replaceState(null, "", addressOf(place));
  const page = mount(answer);
  page.render(createElement(Details, { size }));
  await settle();
  const said = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent);
  const button = () => page.element.querySelector<HTMLElement>("h1 button");
  await press(button());
  return { ...page, said, button };
}

const list = () => document.querySelector<HTMLElement>(".reader-files-over");

/** The rows of the list, the one marked as the open page with a star. */
const rows = () =>
  [...(list()?.querySelectorAll(".page-tree-row, .folder-row") ?? [])].map((row) => {
    const name = row.querySelector(".page-tree-name") ?? row.querySelector(":scope > span");
    const isMarked = row.matches("[data-current], [data-holds-current], [aria-current]");
    return `${isMarked ? "*" : ""}${name?.firstChild?.textContent}`;
  });

const rowOf = (name: string) =>
  [...(list()?.querySelectorAll<HTMLElement>(".page-tree-name, .folder-row") ?? [])].find(
    (one) => (one.querySelector(":scope > span")?.firstChild ?? one).textContent === name,
  );

/** The files that were asked for by themselves. */
const filesAsked = ({ fake }: ReturnType<typeof mount>) => [
  ...new Set(
    fake.sent.flatMap((sent) =>
      sent.type === "get" && sent.path.startsWith("/v1/notebook/") ? [sent.path] : [],
    ),
  ),
];

/** The folders that were read by themselves, in the order they first were. */
const foldersRead = ({ fake }: ReturnType<typeof mount>) => [
  ...new Set(
    fake.sent.flatMap((sent) =>
      sent.type === "get" && sent.path.startsWith("/v1/notebook-level?")
        ? [new URL(sent.path, "http://a").searchParams.get("at")]
        : [],
    ),
  ),
];

const SHELF = [fileAt("a.txt"), fileAt("b.txt"), fileAt("img/c.txt"), fileAt("img/old/d.txt")];
const TEXTS = { "a.txt": "One", "b.txt": "Two", "img/c.txt": "Three" };

/** Answers for the agent's own folder as `own` does, its level too, and for the rest as `task` does. */
const withOwn =
  (task: Answer, own: Answer): Answer =>
  (path) =>
    (path.includes("at=leads") ? own : eitherOf(task, own))(path);

/** Answers for the task's folder alone: the agent's own holds nothing. */
const ofTask = withOwn(shelving(SHELF, TEXTS), shelving([]));

/** As `ofTask`, the list of the whole folder cut short of what `isLeftOut` says. */
const cutShort =
  (isLeftOut: (file: FolderFile) => boolean): Answer =>
  (path) =>
    path === "/v1/tasks/LK-214/files"
      ? { files: SHELF.filter((file) => !isLeftOut(file)), more: true }
      : ofTask(path);

describe("FilesInPlace", () => {
  it("lists the folder's own files with the folders in it closed, and reads one once it is opened", async () => {
    const page = await opened("tasks/LK-214/a.txt", ofTask);
    expect(list()?.querySelector(".beside-own")?.textContent).toBe("LK-214");
    expect(rows()).toEqual(["img", "*a.txt", "b.txt"]);
    expect(foldersRead(page)).toEqual([FOLDERS.task]);
    await press(list()?.querySelector<HTMLElement>(".page-tree-chevron"));
    expect(rows()).toEqual(["img", "old", "c.txt", "*a.txt", "b.txt"]);
    expect(foldersRead(page)).toEqual([FOLDERS.task, `${FOLDERS.task}/img`]);
  });

  it.each([
    { size: "large", shown: ["img", "old", "*c.txt", "a.txt", "b.txt"] },
    { size: "medium", shown: ["img", "old", "*c.txt", "a.txt", "b.txt"] },
    { size: "compact", shown: ["old", "*c.txt"] },
  ] as const)("has the open file's folder open in a $size window", async ({ size, shown }) => {
    await opened("tasks/LK-214/img/c.txt", ofTask, size);
    expect(rows()).toEqual(shown);
  });

  it("goes up to the folder and no further on a phone", async () => {
    await opened("tasks/LK-214/img/c.txt", ofTask, "compact");
    const back = () => list()?.querySelector<HTMLElement>(".bz-way-back");
    expect([back()?.textContent, list()?.querySelector(".beside-own")]).toEqual(["LK-214", null]);
    await press(back());
    expect(rows()).toEqual(["*img", "a.txt", "b.txt"]);
    expect([back(), list()?.querySelector(".beside-own")?.textContent]).toEqual([null, "LK-214"]);
  });

  it.each(["large", "compact"] as const)(
    "opens a file picked in the list in place in a %s window, and closes the list alone for the open one",
    async (size) => {
      const page = await opened("tasks/LK-214/a.txt", ofTask, size);
      const isOpen = () => page.button()?.getAttribute("aria-expanded");
      await press(rowOf("a.txt"));
      expect([isOpen(), window.location.pathname]).toEqual([
        "false",
        addressOf("tasks/LK-214/a.txt"),
      ]);
      await press(page.button());
      expect(isOpen()).toBe("true");
      await press(rowOf("b.txt"));
      expect([isOpen(), window.location.pathname]).toEqual([
        "false",
        addressOf("tasks/LK-214/b.txt"),
      ]);
      expect([page.said(".reader-text"), page.said(".bz-way-back")]).toEqual([["Two"], ["Back"]]);
      expect(document.activeElement?.closest(".agent-file")).not.toBeNull();
    },
  );

  it("keeps the folders open that were opened, from one file to the next", async () => {
    const page = await opened("tasks/LK-214/a.txt", ofTask);
    await press(list()?.querySelector<HTMLElement>(".page-tree-chevron"));
    await press(rowOf("b.txt"));
    await press(page.button());
    expect(rows()).toEqual(["img", "old", "c.txt", "a.txt", "*b.txt"]);
  });

  it("lists the agent's own files apart from its task's", async () => {
    const files = ["n.md", "m.md"].map((name) =>
      fileAt(name, { address: `${FOLDERS.agent}/${name}` }),
    );
    const own = shelving(files, {}, { path: FOLDERS.agent, below: FOLDERS.agent, task: null });
    await opened("leads/lark/n.md", withOwn(shelving(SHELF, TEXTS), own));
    expect(rows()).toEqual(["*n.md", "m.md"]);
  });

  it("opens a file in place that is past the end of the list", async () => {
    const page = await opened(
      "tasks/LK-214/a.txt",
      cutShort(({ path }) => path === "b.txt"),
    );
    await press(rowOf("b.txt"));
    expect(window.location.pathname).toBe(addressOf("tasks/LK-214/b.txt"));
    expect([page.said(".reader-text"), page.said(".empty-state-title")]).toEqual([["Two"], []]);
    // One that the list names isn't asked for by itself.
    expect(filesAsked(page)).toEqual(["/v1/notebook/tasks/LK-214/b.txt"]);
    await press(page.button());
    expect(rows()).toEqual(["img", "a.txt", "*b.txt"]);
  });

  it("offers to pin a file that the list names, and none past its end, which it couldn't say is pinned", async () => {
    const page = await opened(
      "tasks/LK-214/a.txt",
      cutShort(({ path }) => path === "b.txt"),
    );
    const pins = () =>
      [...page.element.querySelectorAll("[aria-pressed]")].map((e) => e.getAttribute("aria-label"));
    const seen = [pins()];
    await press(rowOf("b.txt"));
    expect([...seen, pins()]).toEqual([["Pin a.txt"], []]);
  });

  it("says that a file is gone where it isn't there, though the list has an end", async () => {
    const page = await opened(
      "tasks/LK-214/z.txt",
      cutShort(({ path }) => path.startsWith("img/")),
    );
    expect(page.said(".agent-file .empty-state-title")).toEqual([
      "This agent has no such file now.",
    ]);
  });
});
