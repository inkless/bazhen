import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { workDir } from "./env.ts";
import { appPage, expect, launch, makeProject, newContext, test, uniqueName } from "./page.ts";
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

test("a finished task is found by a word of its brief and by its number, whatever state is chosen", async ({
  page,
}) => {
  const word = uniqueName("found");
  const title = `Water the plants of ${uniqueName("sill")}`;
  await launch(page);
  const act = actOf(page);
  const { taskId, shortId } = await act("/v1/tasks", { title, brief: `The word is ${word}.` });
  await act(`/v1/tasks/${taskId}/finish`, { outcome: "done" });
  await page.goto(appPage("/tasks"));
  const tasks = page.getByRole("main");
  const box = tasks.getByRole("searchbox", { name: "Search tasks and their pages" });

  await tasks.getByRole("button", { name: "State: Any state" }).click();
  await page.getByRole("option", { name: "Available" }).click();
  await box.fill(word.toUpperCase());
  await expect(tasks).toContainText(/No task in that state .*has/);
  await tasks.getByRole("button", { name: "1 of any state and time" }).click();
  const found = tasks
    .getByRole("region", { name: "In the text" })
    .getByRole("link", { name: title });
  await expect(found).toBeVisible();
  await box.press("ArrowDown");
  await expect(found).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(new RegExp(`/tasks/${shortId}$`));
  await page.goBack();
  await expect(found).toBeVisible();
  await expect(box).toHaveValue(word.toUpperCase());

  await box.fill(String(shortId));
  await expect(
    tasks.getByRole("region", { name: "In the name" }).getByRole("link", { name: title }),
  ).toBeVisible();
});

test("a tap on a phone leads from what goes on now to every task, and to one found", async ({
  browser,
  page,
}) => {
  const title = `Sort the notes for ${uniqueName("later")}`;
  await launch(page);
  const act = actOf(page);
  const { taskId, shortId } = await act("/v1/tasks", { title, brief: "By their last change." });
  await act(`/v1/tasks/${taskId}/set`, { putOff: true });
  const context = await newContext(browser, {
    hasTouch: true,
    isMobile: true,
    viewport: { width: 390, height: 844 },
  });
  const phone = await context.newPage();
  await phone.goto(appPage("/tasks"));
  await phone.getByRole("button", { name: /^All .+ tasks?$/ }).tap();
  const putOff = phone.getByRole("region", { name: "Put off" });
  await expect(putOff.getByRole("link", { name: title })).toBeVisible();
  await phone.getByRole("searchbox", { name: "Search tasks and their pages" }).fill(title);
  const found = phone.getByRole("region", { name: "In the name" });
  await found.getByRole("link", { name: title }).tap();
  await expect(phone).toHaveURL(new RegExp(`/tasks/${shortId}$`));
  await context.close();
});

test("on a phone the Tasks screen shows the tasks of the project picked, and its head stays still", async ({
  browser,
  page,
}) => {
  await launch(page);
  const act = actOf(page);
  const [lark, fern] = [uniqueName("lark"), uniqueName("fern")];
  for (const project of [lark, fern]) {
    const folder = join(workDir(), project);
    mkdirSync(folder);
    await makeProject(page, folder);
    await act("/v1/tasks", { title: `Water ${project}`, brief: "Daily.", project });
  }
  const context = await newContext(browser, {
    hasTouch: true,
    isMobile: true,
    viewport: { width: 390, height: 844 },
  });
  const phone = await context.newPage();
  await phone.goto(appPage("/tasks"));
  const available = phone.getByRole("region", { name: "Available" });
  const button = phone.getByRole("main").getByRole("button", { name: /^Project: / });
  const pick = async (name: string) => {
    const closed = await button.boundingBox();
    await button.tap();
    const option = phone.getByRole("option", { name, exact: true });
    await expect(option).toBeVisible();
    expect(await button.boundingBox()).toEqual(closed);
    await option.tap();
    await expect(phone.getByRole("listbox")).toHaveCount(0);
    await expect(button).toHaveText(`Project: ${name}`);
  };

  await pick("All projects");
  await expect(available).toContainText(`Water ${lark}`);
  await expect(available).toContainText(`Water ${fern}`);
  await pick(lark);
  await expect(available).toContainText(`Water ${lark}`);
  await expect(available).not.toContainText(`Water ${fern}`);
  await context.close();
});
