// @vitest-environment happy-dom
import { treeRoom } from "@bazhen/web-ui/page-tree.fixture.ts";
import { act, createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type FolderFile, type FolderFiles, type Read } from "../../subjects/task-files.ts";
import { NOW } from "../fleet/fleet.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { fileAt, shelving } from "../task-files/task-files.fixture.ts";
import { settle } from "../tasks/forms.fixture.ts";
import { FilesSection, type FilesSectionProps } from "./FilesSection.tsx";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const { mount, unmount } = mounted();
let takeRoom: () => void;
beforeEach(() => {
  takeRoom = treeRoom();
});
afterEach(() => {
  unmount();
  takeRoom();
  vi.restoreAllMocks();
});

const FILES = [
  fileAt("plan.md"),
  fileAt("notes.md"),
  fileAt("trial/one.md"),
  fileAt("trial/two.md"),
  fileAt("trial/deep/three.md"),
];

type Over = Partial<Pick<FilesSectionProps, "read" | "size" | "isSought">> & {
  files?: FolderFile[];
  more?: boolean;
};

async function shown({ files = FILES, more = false, read, size = "large", isSought }: Over = {}) {
  const page = mount(shelving(files));
  const value: Read<FolderFiles> = read ?? {
    status: "ready",
    data: { files, more },
  };
  const render = (next: Read<FolderFiles> = value) =>
    page.render(
      createElement(FilesSection, {
        read: next,
        size,
        now: NOW,
        ...(isSought === undefined ? {} : { isSought }),
      }),
    );
  render();
  await settle();
  const foldersRead = () => [
    ...new Set(
      page.fake.sent.flatMap((sent) =>
        sent.type === "get" && sent.path.startsWith("/v1/notebook-level?")
          ? [new URL(sent.path, "http://a").searchParams.get("at")]
          : [],
      ),
    ),
  ];
  return {
    ...page,
    render,
    foldersRead,
    head: () => document.querySelector(".task-part-head")?.textContent,
  };
}

const rows = () =>
  [...(document.querySelector(".task-files-tree")?.querySelectorAll(".page-tree-row") ?? [])].map(
    (row) => row.querySelector(".page-tree-name")?.textContent ?? "",
  );
const folderRows = () =>
  [...document.querySelectorAll(".folder-row")].map(
    (row) => row.querySelector(":scope > span")?.firstChild?.textContent ?? row.textContent ?? "",
  );
const rowOf = (name: string) =>
  [...(document.querySelector(".task-files-tree")?.querySelectorAll(".page-tree-row") ?? [])]
    .find((row) => row.querySelector(".page-tree-name")?.textContent === name)
    ?.querySelector<HTMLElement>(".page-tree-chevron");
const folderButton = (name: string) =>
  [...document.querySelectorAll<HTMLElement>(".folder-row")].find(
    (row) =>
      (row.querySelector(":scope > span")?.firstChild?.textContent ?? row.textContent) === name,
  );
const link = (name: string) =>
  [...document.querySelectorAll<HTMLAnchorElement>("a")].find(
    (one) =>
      one.querySelector(".page-tree-name")?.textContent === name ||
      (one.querySelector(":scope > span")?.firstChild?.textContent ?? one.textContent) === name,
  );

async function press(found: Element | null | undefined) {
  const click = new MouseEvent("click", { bubbles: true, cancelable: true, detail: 0 });
  act(() => void found?.dispatchEvent(click));
  await settle();
}

describe("FilesSection", () => {
  it("lists the task folder's own files and its folders closed, reading a folder only once opened", async () => {
    const page = await shown();
    expect(rows()).toEqual(["trial", "plan.md", "notes.md"]);
    expect(page.foldersRead()).toEqual(["tasks/LK-214"]);
    expect(
      [...document.querySelectorAll(".page-tree-aside")].map((one) => one.textContent),
    ).toEqual(["2.1 KB · 1h", "2.1 KB · 1h"]);
    await press(rowOf("trial"));
    expect(rows()).toEqual(["trial", "deep", "one.md", "two.md", "plan.md", "notes.md"]);
    expect(page.foldersRead()).toEqual(["tasks/LK-214", "tasks/LK-214/trial"]);
    await press(rowOf("deep"));
    expect(rows()).toContain("three.md");
    expect(page.foldersRead()).toEqual([
      "tasks/LK-214",
      "tasks/LK-214/trial",
      "tasks/LK-214/trial/deep",
    ]);
  });

  it("goes into a folder at a time on a phone, and back up to the task's folder", async () => {
    const page = await shown({ size: "compact" });
    expect(folderRows()).toEqual(["trial", "plan.md", "notes.md"]);
    expect(page.head()).toBe("Files5");
    await press(folderButton("trial"));
    expect(folderRows()).toEqual(["deep", "one.md", "two.md"]);
    expect(document.querySelector(".beside-into h2")?.textContent).toBe("trial");
    expect(document.querySelector(".bz-way-back")?.textContent).toBe("LK-214");
    expect(page.foldersRead()).toEqual(["tasks/LK-214", "tasks/LK-214/trial"]);
    await press(folderButton("deep"));
    expect(folderRows()).toEqual(["three.md"]);
    expect(document.querySelector(".beside-into h2")?.textContent).toBe("deep");
    expect(document.querySelector(".bz-way-back")?.textContent).toBe("trial");
    await press(document.querySelector(".bz-way-back"));
    expect(folderRows()).toEqual(["deep", "one.md", "two.md"]);
    await press(document.querySelector(".bz-way-back"));
    expect(folderRows()).toEqual(["trial", "plan.md", "notes.md"]);
    expect(document.querySelector(".beside-into")).toBeNull();
  });

  it("counts every file of the task while the list is whole, beside the rows shown and inside a folder, and none where it says there are more", async () => {
    const whole = await shown({ size: "compact" });
    expect([whole.head(), folderRows()]).toEqual(["Files5", ["trial", "plan.md", "notes.md"]]);
    await press(folderButton("trial"));
    expect([whole.head(), folderRows()]).toEqual(["Files5", ["deep", "one.md", "two.md"]]);
    unmount();
    const cut = await shown({ size: "compact", more: true });
    expect(cut.head()).toBe("Files");
  });

  it("keeps an open folder and focus when the files are read anew", async () => {
    const page = await shown();
    await press(rowOf("trial"));
    const focus = link("one.md");
    expect(focus).not.toBeUndefined();
    focus?.focus();
    expect(document.activeElement).toBe(focus);
    page.render({
      status: "ready",
      data: { files: [fileAt("notes.md"), fileAt("plan.md"), ...FILES.slice(2)], more: false },
    });
    await settle();
    expect(rows()).toEqual(["trial", "deep", "one.md", "two.md", "plan.md", "notes.md"]);
    expect(document.activeElement).toBe(focus);
  });

  it("leaves out an empty folder, says why a failed list failed, and goes to its files when sought", async () => {
    await shown({ files: [] });
    expect(document.querySelector("section")).toBeNull();
    unmount();
    const scroll = vi
      .spyOn(Element.prototype, "scrollIntoView")
      .mockImplementation(() => undefined);
    await shown({
      read: { status: "failed", message: "no answer", data: { files: FILES, more: false } },
      isSought: true,
    });
    expect(document.querySelector(".task-part p")?.textContent).toBe(
      "Couldn't list the task's files: no answer",
    );
    expect(rows()).toEqual(["trial", "plan.md", "notes.md"]);
    expect(scroll).toHaveBeenCalledTimes(1);
    expect(document.activeElement?.tagName).toBe("SECTION");
    unmount();
    const noData = await shown({
      read: { status: "failed", message: "no answer" },
      isSought: true,
    });
    expect(noData.head()).toBe("Files");
    expect(document.querySelector("section")?.querySelector("p")?.textContent).toBe(
      "Couldn't list the task's files: no answer",
    );
  });
});
