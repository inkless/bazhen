import { appPage, expect, launch, test, uniqueName } from "./page.ts";

test("the Tasks screen moves a task as an agent takes it and it is finished, and opens that agent", async ({
  page,
}) => {
  const name = uniqueName("tasker");
  const title = `Fix the build for ${name}`;
  const agentId = await launch(page, name);
  // The daemon refuses a paired browser's action without its page's Origin, which a browser sends.
  const { origin } = new URL(page.url());
  const act = async (path: string, body: object) => {
    const data = { idempotencyKey: crypto.randomUUID(), ...body };
    const res = await page.request.post(path, { headers: { origin }, data });
    expect(res.ok()).toBe(true);
    return Object(await res.json());
  };
  const { taskId } = await act("/v1/tasks", { title, brief: "It fails on Node 26." });

  await page.goto(appPage());
  await page
    .getByRole("navigation", { name: "Rail" })
    .getByRole("link", { name: "Tasks", exact: true })
    .click();
  await expect(page).toHaveURL(/\/tasks$/);
  const available = page.getByRole("region", { name: "Available" });
  await expect(available).toContainText(title);

  await act(`/v1/tasks/${taskId}/assign`, { agentId, role: "worker" });
  const held = page
    .getByRole("main")
    .getByRole("link", { name: new RegExp(`^${title}\\s*, ${name}, `) });
  await expect(held).toBeVisible();
  await expect(available).not.toContainText(title);
  await held.click();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));

  await page.goBack();
  await act(`/v1/tasks/${taskId}/finish`, { outcome: "done" });
  await expect(page.getByRole("region", { name: "Finished, last 24 hours" })).toContainText(title);
  await expect(held).toHaveCount(0);
});
