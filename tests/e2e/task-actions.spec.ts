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
    const { taskId, shortId } = await act("/v1/tasks", {
      title,
      brief: `${title}, in full.`,
      ...under,
    });
    return { id: String(taskId), shortId: String(shortId) };
  };
  const parent = await make("Ship it");
  const child = await make("Write the notes", parent.id);
  const grandchild = await make("Check the links", child.id);
  await page.goto(appPage(`/tasks/${parent.id}`));
  await expect(page).toHaveURL(new RegExp(`/tasks/${parent.shortId}$`));
  const task = page.getByRole("article", { name: "Ship it" });
  await task.getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Cancel task…" }).click();
  const dialog = page.getByRole("alertdialog");
  await expect(dialog.getByRole("listitem")).toHaveText([
    `${child.shortId} Write the notes`,
    `${grandchild.shortId} Check the links`,
  ]);
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(task.getByRole("button", { name: "More" })).toBeFocused();
  expect(await stateOf(page, grandchild.id)).toBe("open");

  await task.getByRole("button", { name: "More" }).click();
  await page.getByRole("menuitem", { name: "Cancel task…" }).click();
  await dialog.getByRole("button", { name: "Cancel task and 2 open subtasks" }).click();
  await expect(task.getByText("Cancelled", { exact: true }).first()).toBeVisible();
  expect(await Promise.all([parent, child, grandchild].map(({ id }) => stateOf(page, id)))).toEqual(
    ["cancelled", "cancelled", "cancelled"],
  );
});
