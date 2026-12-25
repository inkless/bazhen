import { appPage, expect, launch, test, uniqueName } from "./page.ts";
import { actOf } from "./tasks.ts";

test("the Tasks screen moves a task as an agent takes it and it is finished, and leads to that agent", async ({
  page,
}) => {
  const name = uniqueName("tasker");
  const title = `Fix the build for ${name}`;
  const agentId = await launch(page, name);
  const act = actOf(page);
  const { taskId } = await act("/v1/tasks", { title, brief: "It fails on Node 26." });

  await page.goto(appPage());
  await page.getByRole("banner").getByRole("link", { name: "Tasks", exact: true }).click();
  await expect(page).toHaveURL(/\/tasks$/);
  const available = page.getByRole("region", { name: "Available" });
  await expect(available).toContainText(title);

  await act(`/v1/tasks/${taskId}/set`, { putOff: true });
  await expect(available).not.toContainText(title);
  await available.getByRole("button", { name: /more in the backlog$/ }).click();
  await available.getByRole("link", { name: title }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${taskId}$`));
  await page.goBack();
  await expect(available).toContainText(title);

  await act(`/v1/tasks/${taskId}/assign`, { agentId, role: "worker" });
  const held = page.getByRole("main").getByRole("link", { name: `${title}, ${name}, ` });
  await expect(held).toBeVisible();
  await expect(available).not.toContainText(title);
  await held.click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${taskId}$`));
  await page
    .getByRole("main")
    .getByRole("link", { name: `${name}, worker, ` })
    .click();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));

  await page.goBack();
  await page.goBack();
  await act(`/v1/tasks/${taskId}/finish`, { outcome: "done" });
  await expect(page.getByRole("region", { name: "Done, last 24 hours" })).toContainText(title);
  await expect(held).toHaveCount(0);
});
