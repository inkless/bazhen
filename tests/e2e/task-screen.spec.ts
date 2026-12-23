import { appPage, expect, launch, test, uniqueName } from "./page.ts";
import { actOf } from "./tasks.ts";

test("opens a task from the board, and shows who takes it and what is noted as it happens", async ({
  page,
}) => {
  const name = uniqueName("opener");
  const title = `Fix the build for ${name}`;
  const agentId = await launch(page, name);
  const act = actOf(page);
  const { taskId } = await act("/v1/tasks", { title, brief: "It fails on Node 26.\nOnly in CI." });

  await page.goto(appPage("/tasks"));
  const board = page.getByRole("main");
  await board.getByRole("link", { name: title, exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${taskId}$`));
  const task = page.getByRole("article", { name: title });
  await expect(task.getByText("It fails on Node 26.\nOnly in CI.")).toBeVisible();
  await expect(task.getByText("No one is on it.")).toBeVisible();

  await act(`/v1/tasks/${taskId}/assign`, { agentId, role: "worker" });
  await expect(task.getByRole("link", { name: `${name}, worker, ` })).toBeVisible();
  await act(`/v1/tasks/${taskId}/finish`, { outcome: "done", note: "It was the lockfile." });
  await expect(task.getByText("Done", { exact: true })).toBeVisible();
  await expect(task.getByText("It was the lockfile.")).toBeVisible();
});

test("opens a held task from its row's own link, beside the one to its agent", async ({ page }) => {
  const name = uniqueName("holder");
  const title = `Hold the build for ${name}`;
  const agentId = await launch(page, name);
  const act = actOf(page);
  const { taskId } = await act("/v1/tasks", { title, brief: "Hold it." });
  await act(`/v1/tasks/${taskId}/assign`, { agentId, role: "worker" });

  await page.goto(appPage("/tasks"));
  await page.getByRole("link", { name: `Open task ${title}` }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${taskId}$`));
  await expect(page.getByRole("heading", { name: title })).toBeVisible();
  // Every spec shares the daemon, and one of them expects no open task.
  await act(`/v1/tasks/${taskId}/finish`, { outcome: "done" });
});

test("says there is no such task for an id it doesn't have, or one that isn't an id", async ({
  page,
}) => {
  await page.goto(appPage("/tasks/task_0190000000007000800000000000ffff"));
  await expect(page.getByText("There's no such task.")).toBeVisible();
  await page.goto(appPage("/tasks/not-a-task"));
  await expect(page.getByText("There's no such task.")).toBeVisible();
  await page.getByRole("link", { name: "Go to Tasks" }).click();
  await expect(page).toHaveURL(/\/tasks$/);
});
