import { appPage, expect, launch, test, uniqueName } from "./page.ts";
import { actOf, startOn } from "./tasks.ts";

test("the Tasks screen moves a task as an agent takes it and it is finished, and leads to that agent", async ({
  page,
}) => {
  const name = uniqueName("tasker");
  const title = `Fix the build for ${name}`;
  // The board starts in the current project, and an agent opened first makes its own that: No
  // project here, where the task is too, and not one that another spec made.
  await launch(page);
  const act = actOf(page);
  const { taskId, shortId } = await act("/v1/tasks", { title, brief: "It fails on Node 26." });

  await page.goto(appPage());
  await page.getByRole("banner").getByRole("link", { name: "Tasks", exact: true }).click();
  await expect(page).toHaveURL(/\/tasks$/);
  const available = page.getByRole("region", { name: "Available" });
  await expect(available).toContainText(title);

  await act(`/v1/tasks/${taskId}/set`, { putOff: true });
  await expect(available.getByRole("link", { name: title })).toHaveCount(0);
  await page.getByRole("button", { name: /^All .+ tasks?$/ }).click();
  const putOff = page.getByRole("region", { name: "Put off" });
  await putOff.getByRole("link", { name: title }).click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${shortId}$`));
  await page.goBack();
  await expect(putOff).toContainText(title);

  const agentId = await startOn(page, taskId, name);
  const held = page.getByRole("main").getByRole("link", { name: `${title}, agent ${name}` });
  await expect(held).toBeVisible();
  await expect(putOff.getByRole("link", { name: title })).toHaveCount(0);
  await held.click();
  await expect(page).toHaveURL(new RegExp(`/tasks/${shortId}$`));
  await page
    .getByRole("main")
    .getByRole("link", { name: `agent ${name}, worker, ` })
    .click();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));

  await page.goBack();
  await page.goBack();
  await act(`/v1/tasks/${taskId}/finish`, { outcome: "done" });
  await expect(page.getByRole("region", { name: "Done", exact: true })).toContainText(title);
  await expect(held).toHaveCount(0);
});

test("a tap on a phone leads from what goes on now to every task", async ({ browser, page }) => {
  const title = `Sort the notes for ${uniqueName("later")}`;
  await launch(page);
  const act = actOf(page);
  const { taskId } = await act("/v1/tasks", { title, brief: "By their last change." });
  await act(`/v1/tasks/${taskId}/set`, { putOff: true });
  const context = await browser.newContext({
    hasTouch: true,
    isMobile: true,
    viewport: { width: 390, height: 844 },
  });
  const phone = await context.newPage();
  await phone.goto(appPage("/tasks"));
  await phone.getByRole("button", { name: /^All .+ tasks?$/ }).tap();
  const putOff = phone.getByRole("region", { name: "Put off" });
  await expect(putOff.getByRole("link", { name: title })).toBeVisible();
  await context.close();
});
