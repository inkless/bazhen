import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { workDir } from "./env.ts";
import { appPage, expect, screen, test, uniqueName } from "./page.ts";
import { launchProbe, launchProbeIn } from "./probe.ts";

// The new app's dialog that starts an agent, end to end: the page, the daemon and a holder.

test("an agent is started from another's terminal, through Go to, and its page opens", async ({
  page,
}) => {
  const { agentId } = await launchProbe(page);
  await page.goto(appPage(`/agents/${agentId}`));
  await expect.poll(() => screen(page), { timeout: 15_000 }).toContain("key-probe ready");
  await page.getByRole("textbox", { name: "Terminal input" }).focus();

  await page.keyboard.press("Control+Shift+KeyK");
  await expect(page.getByRole("textbox", { name: "Go to" })).toBeFocused();
  await page.keyboard.type("start an agent");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  await expect(dialog.getByRole("textbox", { name: "Directory" })).toBeFocused();

  await page.keyboard.type(`${workDir()}/no-such-folder`);
  await page.keyboard.press("Enter");
  await expect(dialog.getByRole("alert")).toContainText("does not exist");
  await expect(dialog.getByRole("textbox", { name: "Directory" })).toHaveAccessibleDescription(
    /does not exist/,
  );

  const name = uniqueName("wren");
  await dialog.getByRole("textbox", { name: "Directory" }).fill(workDir());
  await dialog.getByRole("textbox", { name: "Name" }).fill(name);
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0, { timeout: 20_000 });
  await expect(page).toHaveURL(/\/agents\/agent_[0-9a-f]+$/);
  await expect(page).not.toHaveURL(new RegExp(agentId));
  await expect(page.getByRole("main")).toBeFocused();
  await expect(
    page.getByRole("navigation", { name: "Rail" }).locator('[aria-current="page"]'),
  ).toContainText(name);
});

test("an agent is started in a project, as a Worker, in the folder of its agents", async ({
  page,
}) => {
  const project = uniqueName("lark");
  const folder = join(workDir(), project);
  mkdirSync(folder);
  const { agentId } = await launchProbeIn(page, folder);
  await page.goto(appPage(`/agents/${agentId}`));
  await page.getByRole("button", { name: "Start an agent" }).click();
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  await expect(dialog.getByRole("radio", { name: /^Plain/ })).toBeChecked();

  const chosen = dialog.getByRole("button", { name: /^Project:/ });
  await chosen.click();
  await expect(dialog.getByRole("textbox", { name: "Filter projects" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(chosen).toBeFocused();
  await chosen.click();
  await page.keyboard.type(project);
  await page.keyboard.press("Enter");
  await expect(chosen).toBeFocused();
  await expect(chosen).toContainText(project);
  await expect(dialog.getByText(`Starts in ${folder}`)).toBeVisible();
  await expect(dialog.getByRole("radio", { name: /^Worker/ })).toBeChecked();

  const name = uniqueName("wren");
  await dialog.getByRole("textbox", { name: "Name" }).fill(name);
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0, { timeout: 20_000 });
  await expect(page).not.toHaveURL(new RegExp(agentId));
  const started: unknown = await (await page.request.get("/v1/state")).json();
  expect(Reflect.get(Object(started), "agents")).toContainEqual(
    expect.objectContaining({ name, project, cwd: folder, role: "worker" }),
  );
});
