// @vitest-environment happy-dom
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { framed } from "../../shell/frame.fixture.ts";
import { FrameContext } from "../../shell/frame.ts";
import { mounted } from "../needs-you/needs.fixture.ts";
import { refusing, settle } from "../tasks/forms.fixture.ts";
import { TaskFileScreen } from "./TaskFileScreen.tsx";
import { fileAt, holding } from "./task-files.fixture.ts";

const { mount, unmount } = mounted();
afterEach(() => {
  unmount();
  window.history.replaceState(null, "", "/");
});

/** Follows an old link to the file at `path` of LK-214, opened from Tasks. */
async function followed(path: string, answer: (path: string) => unknown) {
  window.history.replaceState({ from: "/tasks" }, "", "/old");
  const steps = window.history.length;
  const page = mount(answer);
  const screen = createElement(TaskFileScreen, { id: "LK-214", path });
  page.render(createElement(FrameContext, { value: framed().ways }, screen));
  await settle();
  const link = page.element.querySelector("a");
  return {
    at: window.location.pathname,
    steps: window.history.length - steps,
    state: window.history.state as unknown,
    said: page.element.querySelector(".empty-state-title")?.textContent,
    way: link && [link.textContent, link.getAttribute("href")],
  };
}

describe("TaskFileScreen", () => {
  it("leads on to the file's page in the notebook, keeping where the person came from", async () => {
    const file = fileAt("files/a b.txt", { address: "projects/lark/tasks/LK-214/files/a%20b.txt" });
    expect(await followed(file.path, holding([file]))).toMatchObject({
      at: "/notebook/projects/lark/tasks/LK-214/files/a%20b.txt",
      steps: 0,
      state: { from: "/tasks" },
    });
  });

  it.each(["../../secret.txt", "tasks/LK-9/plan.md", "Plan.md", "%70lan.md"])(
    "goes nowhere for a path the task's list doesn't name: %s",
    async (path) => {
      expect(await followed(path, holding([fileAt("plan.md")]))).toMatchObject({
        at: "/old",
        said: "There's no such file in the task's folder.",
        way: ["Go to the task", "/tasks/LK-214"],
      });
    },
  );

  it("says there is no such task at an address of none", async () => {
    const answer = refusing("/files", ["not_found", "no such task"]);
    expect((await followed("plan.md", answer)).said).toBe("There's no such task.");
  });
});
