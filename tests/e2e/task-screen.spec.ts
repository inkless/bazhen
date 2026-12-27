import { appPage, expect, launch, test, uniqueName } from "./page.ts";
import { actOf, startOn } from "./tasks.ts";

test("opens a task from the board, and shows who takes it and what is noted as it happens", async ({
  page,
}) => {
  const name = uniqueName("opener");
  const title = `Fix the build for ${name}`;
  // The board starts in the current project, and an agent opened first makes its own that: No
  // project here, where the task is too, and not one that another spec made.
  await launch(page);
  const act = actOf(page);
  const brief = "It fails on Node 26.\nOnly in CI.";
  const { taskId, shortId } = await act("/v1/tasks", { title, brief });

  await page.goto(appPage("/tasks"));
  const board = page.getByRole("main");
  await board.getByRole("link", { name: `${shortId} ${title}`, exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${shortId}$`));
  const task = page.getByRole("article", { name: title });
  await expect(task.getByText("It fails on Node 26.")).toHaveText(
    "It fails on Node 26. Only in CI.",
    { useInnerText: true },
  );
  await expect(task.getByText("No one is on it.")).toBeVisible();

  await startOn(page, taskId, name);
  await expect(task.getByRole("link", { name: `agent ${name}, worker, ` })).toBeVisible();
  await act(`/v1/tasks/${taskId}/finish`, { outcome: "done", note: "It was the lockfile." });
  const ended = task.getByRole("region", { name: "How it ended" });
  await expect(ended).toContainText(/^Finished .+ by you/);
  await expect(ended.getByText("It was the lockfile.")).toBeVisible();
});

test("opens an ended task again, saying what should change, and gives it back to its agent", async ({
  page,
}) => {
  const name = uniqueName("again");
  const title = `Write a haiku for ${name}`;
  await page.goto(appPage("/tasks"));
  const act = actOf(page);
  const { taskId } = await act("/v1/tasks", { title, brief: "About rain." });
  await startOn(page, taskId, name);
  await act(`/v1/tasks/${taskId}/finish`, { outcome: "done" });

  await page.goto(appPage(`/tasks/${taskId}`));
  const task = page.getByRole("article", { name: title });
  await task.getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Open again" }).click();
  const form = page.getByRole("dialog", { name: "Open again" });
  await expect(form.getByText("It goes back to the agent last on it.")).toBeVisible();
  await form.getByLabel("What should change?").fill("Make it rhyme.");
  await form.getByRole("button", { name: "Send" }).click();
  await expect(form).toHaveCount(0);
  const before = `agent ${name}, worker, on it to the end`;
  await expect(task.getByRole("link", { name: before, exact: true })).toBeVisible();
  const now = new RegExp(`^agent ${name}, worker, (?!on it to the end$)`);
  await expect(task.getByRole("link", { name: now })).toBeVisible();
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
