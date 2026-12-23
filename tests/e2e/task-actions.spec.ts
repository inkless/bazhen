import type { Page } from "@playwright/test";
import { appPage, expect, generationOf, launch, test, uniqueName } from "./page.ts";
import { actOf } from "./tasks.ts";

test("gives an agent a new task, shows it in the rail, says a refusal, unassigns it, and marks it done", async ({
  page,
}) => {
  const name = uniqueName("taker");
  const title = `Fix the build for ${name}`;
  await launch(page, name);
  await page.goto(appPage("/tasks"));
  await page.getByRole("button", { name: "New task" }).click();
  const form = page.getByRole("dialog", { name: "New task" });
  await form.getByLabel("Title").fill(title);
  await form.getByLabel("Brief").fill("It fails on Node 26.");
  await form.getByLabel("Agent").selectOption({ label: name });
  await expect(form.getByLabel("Role")).toHaveValue("worker");
  await form.getByRole("button", { name: "Create task" }).click();

  const task = page.getByRole("article", { name: title });
  await expect(task.getByText("It fails on Node 26.")).toBeVisible();
  await expect(task.getByRole("link", { name: `${name}, worker, ` })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Rail" }).getByText(title)).toBeVisible();

  await page.route("**/v1/tasks/*/assign", (route) =>
    route.fulfill({ status: 409, json: { error: "conflict", message: "already on the task" } }),
  );
  const assign = task.getByRole("form", { name: "Assign" });
  await assign.getByLabel("Agent").selectOption({ label: name });
  await assign.getByRole("button", { name: "Assign" }).click();
  await expect(assign.getByRole("alert")).toHaveText("already on the task");
  await expect(assign.getByRole("button", { name: "Assign" })).toBeEnabled();
  await page.unrouteAll({ behavior: "ignoreErrors" });

  await task.getByRole("button", { name: `Unassign ${name}` }).click();
  await expect(task.getByText("No one is on it.")).toBeVisible();
  await expect(task.getByRole("region", { name: "The task in full" })).toBeFocused();
  await task.getByRole("button", { name: "Mark done…" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Mark done" }).click();
  await expect(task.getByText("Done", { exact: true })).toBeVisible();
  await expect(task.getByRole("button", { name: "Mark done…" })).toHaveCount(0);
});

test("offers a task only to agents not ended, each by its name", async ({ page }) => {
  const name = uniqueName("closer");
  const agentId = await launch(page, name);
  const act = actOf(page);
  const generation = await generationOf(page, agentId);
  await page.goto(appPage("/tasks"));
  await page.getByRole("button", { name: "New task" }).click();
  const form = page.getByRole("dialog", { name: "New task" });
  const offered = form.getByLabel("Agent").getByRole("option", { name, exact: true });
  await expect(offered).toHaveCount(1);
  await act(`/v1/agents/${agentId}/close`, { generation });
  await expect(offered).toHaveCount(0);
  await expect(form.getByLabel("Agent")).toBeVisible();
});

const stateOf = async (page: Page, taskId: string) =>
  Reflect.get(Object(await (await page.request.get(`/v1/tasks/${taskId}`)).json()), "state");

test("cancels a task with every open subtask below it, listed first and only on confirm", async ({
  page,
}) => {
  await page.goto("/");
  const act = actOf(page);
  const make = async (title: string, parentTaskId?: string) => {
    const under = parentTaskId === undefined ? {} : { parentTaskId };
    return String(
      (await act("/v1/tasks", { title, brief: `${title}, in full.`, ...under })).taskId,
    );
  };
  const parent = await make("Ship it");
  const child = await make("Write the notes", parent);
  const grandchild = await make("Check the links", child);
  await page.goto(appPage(`/tasks/${parent}`));
  const task = page.getByRole("article", { name: "Ship it" });
  await expect(task.getByRole("button", { name: "Mark done…" })).toBeDisabled();
  await task.getByRole("button", { name: "Cancel task…" }).click();
  const dialog = page.getByRole("alertdialog");
  await expect(dialog.getByRole("listitem")).toHaveText(["Write the notes", "Check the links"]);
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  expect(await stateOf(page, grandchild)).toBe("open");

  await task.getByRole("button", { name: "Cancel task…" }).click();
  await dialog.getByRole("button", { name: "Cancel task and 2 open subtasks" }).click();
  await expect(task.getByText("Cancelled", { exact: true }).first()).toBeVisible();
  expect(
    await Promise.all([parent, child, grandchild].map((taskId) => stateOf(page, taskId))),
  ).toEqual(["cancelled", "cancelled", "cancelled"]);
});
