// @vitest-environment happy-dom
import { act, createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { ProjectsProvider } from "../../shell/project.tsx";
import { type Groups, type Listed, projectsBody, rowsBody } from "../../shell/projects.fixture.ts";
import { FOLDERS, folderOf, NOW, THIRTY } from "../../subjects/notebook.fixture.ts";
import type { Notebook, NotebookFolder } from "../../subjects/task-files.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { button, press, settle } from "../tasks/forms.fixture.ts";
import { NotebookChoicesProvider } from "./choices.tsx";
import { NotebookScreen } from "./NotebookScreen.tsx";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const FLEET: Groups = [["larkspur", [1]]];
const PROJECTS: readonly Listed[] = [
  [1, "larkspur"],
  [2, "quince"],
];

type Given = {
  folders?: readonly NotebookFolder[];
  more?: boolean;
  answer?: () => unknown;
  /** The fleet's projects with their agents; null while they aren't read. */
  fleet?: Groups | null;
  /** The projects the person made; null while they aren't read. */
  projects?: readonly Listed[] | null;
};

/** The page over a notebook of `folders`, with the person in the first project that has an agent. */
async function open({
  folders = FOLDERS,
  more = false,
  answer = (): Notebook => ({ folders: [...folders], more }),
  fleet = FLEET,
  projects = PROJECTS,
}: Given = {}) {
  const page = mount(answer);
  /** Draws the page, or what is there while a file is read. */
  const show = (isShown: boolean) =>
    page.render(
      createElement(
        ProjectsProvider,
        null,
        createElement(
          NotebookChoicesProvider,
          null,
          isShown ? createElement(NotebookScreen, { now: NOW }) : null,
        ),
      ),
    );
  show(true);
  if (fleet !== null) {
    act(() => page.fake.view(page.fake.subOf("agents"), projectsBody(fleet)));
    if (projects !== null) {
      act(() => page.fake.view(page.fake.subOf("work.projects"), rowsBody(projects)));
    }
  }
  await settle();
  const texts = (selector: string) =>
    [...page.element.querySelectorAll(selector)].map((e) => e.textContent);
  const card = (name: string) => {
    const found = [...page.element.querySelectorAll(".notebook-folder")].find((e) =>
      e.querySelector("h2")?.textContent.includes(name),
    );
    if (found === undefined) throw new Error(`no folder "${name}"`);
    return found;
  };
  return {
    texts,
    show,
    names: () => texts("h2"),
    /** The words of each file of the folder `name`, without its age. */
    files: (name: string) =>
      [...card(name).querySelectorAll(".notebook-file")].map((e) => e.textContent),
    links: (name: string) =>
      [...card(name).querySelectorAll(".notebook-link")].map((e) => [
        e.textContent,
        e.getAttribute("href"),
      ]),
  };
}

/** Types `text` in the page's box. */
function type(text: string) {
  act(() => {
    const field = document.querySelector<HTMLInputElement>("input");
    const own = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
    own?.set?.call(field, text);
    field?.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

/** Picks `to` in the menu of projects, which says `from` now. */
async function pick(from: string, to: string) {
  await press(`Folders of: ${from}`);
  const items = [...document.querySelectorAll<HTMLElement>("[role^=menuitem]")];
  const found = items.find((item) => item.textContent === to);
  if (found === undefined) throw new Error(`no project "${to}" to pick`);
  act(() => found.click());
  await settle();
  return items.map((item) => item.textContent);
}

describe("NotebookScreen", () => {
  it("opens in the project the person is in, its own folder first", async () => {
    const { names, texts } = await open();
    expect(names()).toEqual([
      "larkspur",
      "releases/notes-0-9",
      "LK-214 Keep both when the same paragraph changed on two devices",
      "research",
      "LK-207 Say which device a kept paragraph came from",
      "LK-198 Move old notes to the new table",
    ]);
    expect(texts("header p")).toEqual(["its own folder, read by every agent in it"]);
  });

  it("opens on the tasks in no project where the person is in none", async () => {
    const { names } = await open({ fleet: [["", [1]]], projects: ["none"] });
    expect(names()).toEqual(["Try the new model", "Compare two laptops"]);
  });

  it("shows no folder until it knows which project the person is in", async () => {
    for (const unread of [{ fleet: null }, { projects: null }]) {
      const { names, texts } = await open(unread);
      expect([names(), texts(".empty-state-title")]).toEqual([[], []]);
      unmount();
    }
  });

  it("shows a folder's three newest files, and leads to all of them and to its task", async () => {
    const { files, links } = await open();
    expect(files("LK-214")).toEqual(["handoff.md", "timings.html", "merge-rules.md"]);
    expect(links("LK-214")).toEqual([
      ["Go to the task", "/tasks/LK-214"],
      ["All 20 files", "/notebook/projects/larkspur/tasks/LK-214/handoff.md"],
    ]);
  });

  it("leads to no list where every file is shown, and to no task where there is none", async () => {
    const { links } = await open();
    expect(links("research")).toEqual([]);
  });

  it("keeps the versions kept of a file out of the newest, but in the count", async () => {
    const folder = folderOf("larkspur", "research", { "old.md": 1, "plan.md": 5 });
    const files = folder.files.map((file) => ({ ...file, kept: file.path === "old.md" }));
    const page = await open({ folders: [{ ...folder, files }] });
    expect(page.files("research")).toEqual(["plan.md"]);
    expect(page.links("research").map(([words]) => words)).toEqual(["All 2 files"]);
  });

  it("offers every project and names each folder's in the list of all", async () => {
    const { names } = await open();
    const offered = await pick("larkspur", "All projects");
    expect(offered).toEqual(["All projects", "larkspur", "quince", "field-notes", "No project"]);
    expect(names().slice(0, 3)).toEqual([
      "larkspur · releases/notes-0-9",
      "larkspur · LK-214 Keep both when the same paragraph changed on two devices",
      "field-notes · FN-31 Draw the map without the network",
    ]);
    expect(names()).toContain("No project · Try the new model");
    expect(names()).toContain("quince");
  });

  it("finds files by a part of their names, in the project picked", async () => {
    const { names, files } = await open();
    type("PLAN");
    expect(names()).toEqual([
      "LK-207 Say which device a kept paragraph came from",
      "LK-198 Move old notes to the new table",
    ]);
    expect(files("LK-207")).toEqual(["plan.md"]);
  });

  it("says when more files were found than it shows", async () => {
    const { texts } = await open({ folders: THIRTY });
    type("part");
    expect(texts(".notebook-file").length).toBe(100);
    expect(texts(".notebook-folders > p")).toEqual([
      "Only the first 100 files found are shown. Type more of the name.",
    ]);
  });

  it("says when nothing is found, and when nothing is written", async () => {
    const { texts } = await open();
    type("invoice");
    expect(texts(".empty-state-title")).toEqual(["No file here has that in its name."]);
    unmount();
    const none = await open({ folders: [] });
    expect(none.texts(".empty-state-title")).toEqual(["Nothing is written in larkspur yet."]);
  });

  it("says when the notebook was too large to list whole", async () => {
    const { texts } = await open({ more: true });
    expect(texts(".notebook-folders > p")).toEqual([
      "The notebook is too large to list whole, so some files are missing here. Each still opens at its address.",
    ]);
  });

  it("says why the notebook can't be listed, and not that nothing is written", async () => {
    const { texts } = await open({
      answer: () => Promise.reject(new Error("the daemon doesn't answer")),
    });
    expect(document.body.textContent).toContain(
      "Can't list the notebook: the daemon doesn't answer",
    );
    expect(texts(".empty-state-title")).toEqual([]);
  });

  it("keeps the project picked and the words typed while a file is read", async () => {
    const { show, names } = await open();
    await pick("larkspur", "field-notes");
    type("map");
    show(false);
    expect(names()).toEqual([]);
    show(true);
    await settle();
    expect(names()).toEqual(["FN-31 Draw the map without the network"]);
    expect(document.querySelector("input")?.value).toBe("map");
    expect(button("Folders of: field-notes")).toBeDefined();
  });
});
