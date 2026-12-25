import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import type { Page } from "@playwright/test";
import { appPage, expect, test, uniqueName } from "./page.ts";
import { actOf, startOn } from "./tasks.ts";

/** Makes an open task whose folder holds `files`, by their paths, and answers its id and title. */
async function taskWith(page: Page, files: Readonly<Record<string, string>>) {
  const name = uniqueName("files");
  const title = `Read what ${name} wrote`;
  await page.goto(appPage("/tasks"));
  const act = actOf(page);
  const { taskId } = await act("/v1/tasks", { title, brief: "Write it down." });
  await startOn(page, taskId, name);
  const shown: unknown = await (await page.request.get(appPage(`/v1/tasks/${taskId}`))).json();
  const folder = String(Reflect.get(Object(shown), "folder"));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), text);
  }
  // Every spec shares the daemon, and one of them expects no open task.
  const finish = () => act(`/v1/tasks/${taskId}/finish`, { outcome: "done" });
  return { taskId: String(taskId), title, finish };
}

const LONG = Array.from({ length: 80 }, (_, i) => `Line ${i}.`).join("\n\n");

test("opens a task's file from its page, goes about in it, and back", async ({ page }) => {
  const odd = "files/a b#c%2e?.txt";
  const { taskId, title, finish } = await taskWith(page, {
    "plan.md": `# The plan\n\nSee [the notes](notes.md).\n\n${LONG}\n\n## The end\n`,
    "notes.md": "# The notes\n",
    [odd]: "<b>as it is</b>",
    "files/a.bin": "a\0b",
  });
  await page.goto(appPage(`/tasks/${taskId}`));
  const listed = page.getByRole("article", { name: title }).getByRole("region", { name: "Files" });
  await expect(listed.getByRole("link")).toHaveText(["plan.md", "notes.md", odd, "files/a.bin"]);
  await listed.getByRole("link", { name: "plan.md" }).click();

  const plan = page.getByRole("article", { name: "plan.md" });
  const files = page.getByRole("navigation", { name: "Files of the task" });
  await expect(plan.getByRole("heading", { name: "The plan" })).toBeVisible();
  await expect(files.locator("[aria-current]")).toHaveText(/plan\.md$/);
  const end = plan.getByRole("heading", { name: "The end" });
  await expect(end).not.toBeInViewport();
  await page
    .getByRole("navigation", { name: "On this page" })
    .getByRole("button", { name: "The end" })
    .click();
  await expect(end).toBeInViewport();
  await expect(end).toBeFocused();

  await plan.getByRole("link", { name: "the notes" }).click();
  await expect(page.getByRole("heading", { name: "The notes" })).toBeVisible();
  await files.getByRole("link", { name: odd }).click();
  await expect(page.getByText("<b>as it is</b>", { exact: true })).toBeVisible();
  // The address names the file alone, so it opens the same one on its own.
  await page.reload();
  await expect(page.getByText("<b>as it is</b>", { exact: true })).toBeVisible();
  await files.getByRole("link", { name: "files/a.bin" }).click();
  await expect(page.getByText("It isn't text, so it can't be shown here.")).toBeVisible();
  await page.getByRole("link", { name: "Back to the task" }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${taskId}$`));
  await finish();
});

test("shows a file alone in a narrow window, never wider than it", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const wide = `| ${"a".repeat(90)} | b |\n| - | - |\n| c | ${"d".repeat(90)} |`;
  const { taskId, finish } = await taskWith(page, {
    "plan.md": `# The plan\n\n${"w".repeat(300)}\n\n${wide}\n\n${LONG}\n\n## The end\n`,
    "handoff.md": "# Where it stands\n",
  });
  await page.goto(appPage(`/tasks/${taskId}/files/plan.md`));
  await expect(page.getByRole("heading", { name: "The plan" })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Files of the task" })).toBeHidden();
  const past = await page
    .locator("html, .bz-scroll-pane")
    .evaluateAll((all) => all.map((e) => e.scrollWidth - e.clientWidth));
  expect(past).toEqual([0, 0]);

  await page.getByRole("button", { name: "Outline" }).click();
  const outline = page.getByRole("dialog", { name: "On this page" });
  // Playwright scrolls to what it presses, which can push a sheet off as it slides in; a person
  // presses it once it rests.
  await expect
    .poll(async () => {
      const box = await outline.boundingBox();
      return box === null ? Infinity : Math.abs(box.y + box.height - 844);
    })
    .toBeLessThanOrEqual(1);
  await outline.getByRole("button", { name: "The end" }).click();
  await expect(outline).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "The end" })).toBeInViewport();
  await expect(page.getByRole("heading", { name: "The end" })).toBeFocused();

  const main = page.getByRole("navigation", { name: "Main files" });
  await main.getByRole("link", { name: "handoff.md" }).click();
  await expect(page.getByRole("heading", { name: "Where it stands" })).toBeVisible();
  await main.getByRole("link", { name: "All 2 files" }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${taskId}$`));
  await finish();
});
