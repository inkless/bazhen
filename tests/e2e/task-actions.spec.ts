import type { Page } from "@playwright/test";
import { appPage, expect, test } from "./page.ts";
import { actOf } from "./tasks.ts";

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
