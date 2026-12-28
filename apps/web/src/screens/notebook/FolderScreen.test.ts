// @vitest-environment happy-dom
import { act, createElement, type ReactElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { fileRow, levelsOf, shelfOf } from "../../subjects/notebook-level.fixture.ts";
import { NOW } from "../../subjects/notebook.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { settle } from "../tasks/forms.fixture.ts";
import { NotebookChoicesProvider } from "./choices.tsx";
import { FolderScreen } from "./FolderScreen.tsx";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

const SHELF = shelfOf(
  ["projects/lark-20a2/tasks/LK-9/pages/a.html", "projects/lark-20a2/tasks/LK-9/plan.md"].map(
    (path) => fileRow(path),
  ),
  {
    "projects/lark-20a2": { project: "larkspur" },
    "projects/lark-20a2/tasks/LK-9": {
      task: { id: wireId("task", 9), shortId: "LK-9", title: "Keep the cart" },
    },
  },
);

/** The page of the folder at `path`, come to from `from` or by its address. */
async function folder(path: string, from: string | null = null) {
  window.history.replaceState(from === null ? null : { from }, "", `/notebook/${path}/`);
  const { element, render } = mount(levelsOf(SHELF));
  render(createElement(FolderScreen, { path, now: NOW }));
  await settle();
  const said = (selector: string) =>
    [...element.querySelectorAll(selector)].map((one) => [
      one.textContent,
      ...(one.hasAttribute("href") ? [one.getAttribute("href")] : []),
    ]);
  return { element, said };
}

describe("FolderScreen", () => {
  it("lists what is in the folder, a folder leading to its page and a file to its own", async () => {
    const { said } = await folder("projects/lark-20a2/tasks/LK-9");
    expect(said("h1, .bz-page-head .task-link")).toEqual([
      ["LK-9 Keep the cart"],
      ["Go to the task", "/tasks/LK-9"],
    ]);
    expect(said(".folder-row")).toEqual([
      ["pages", "/notebook/projects/lark-20a2/tasks/LK-9/pages/"],
      ["plan.md2.1 KB · 3h", "/notebook/projects/lark-20a2/tasks/LK-9/plan.md"],
    ]);
  });

  it("leads to the folder it is in, and from a project's to the notebook", async () => {
    const back: unknown[] = [];
    for (const path of ["projects/lark-20a2/tasks/LK-9", "projects/lark-20a2", "reading"]) {
      const { said } = await folder(path);
      back.push(...said("a.bz-way-back, .page-message a"));
      unmount();
    }
    expect(back).toEqual([
      ["Back to tasks", "/notebook/projects/lark-20a2/tasks/"],
      ["Back to Notebook", "/notebook"],
      ["Back to Notebook", "/notebook"],
    ]);
  });

  it("leads back to the page the person came from, one folder at a time", async () => {
    const { element, said } = await folder("projects/lark-20a2/tasks/LK-9", "/tasks/LK-9");
    expect(said(".bz-way-back")).toEqual([["Back to LK-9", "/tasks/LK-9"]]);
    act(() => element.querySelector<HTMLElement>("a.folder-row")?.click());
    expect([window.location.pathname, window.history.state]).toEqual([
      "/notebook/projects/lark-20a2/tasks/LK-9/pages/",
      { from: "/notebook/projects/lark-20a2/tasks/LK-9/", before: ["/tasks/LK-9"] },
    ]);
  });

  it("shows as many of its files as before when the person comes back to it", async () => {
    const files = Array.from({ length: 201 }, (_, i) => fileRow(`many/${i}.md`));
    const { element, render } = mount(levelsOf(shelfOf(files)));
    const screen = createElement(FolderScreen, { path: "many", now: NOW });
    const rowsOf = async (shown: ReactElement | null) => {
      render(createElement(NotebookChoicesProvider, null, shown));
      await settle();
      return element.querySelectorAll(".folder-row").length;
    };
    expect(await rowsOf(screen)).toBe(200);
    act(() => element.querySelector<HTMLElement>(".folder-says button")?.click());
    await settle();
    expect([await rowsOf(null), await rowsOf(screen)]).toEqual([0, 201]);
  });

  it("says that there is no such folder", async () => {
    const { said } = await folder("projects/gone");
    expect(said(".empty-state-title")).toEqual([["There's no such folder in the notebook."]]);
  });
});
