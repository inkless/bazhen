import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { workDir } from "./env.ts";
import { closableAgents, closeAgents } from "./daemons.ts";
import {
  appPage,
  daemonHome,
  expect,
  makeProject,
  NO_PROJECT,
  post,
  projectIds,
  screen,
  test,
  uniqueName,
} from "./page.ts";
import { launchProbe, launchProbeIn } from "./probe.ts";

// The web app's dialog that starts an agent, end to end: the page, the daemon and a holder.

/** The shells a test opened, closed as it ends. */
const shells = new Set<string>();

async function openShell(page: Page): Promise<void> {
  const opened = await post(page, "/v1/shells", { cwd: workDir() });
  shells.add(String(Reflect.get(opened, "terminalId")));
}

test.afterEach(async ({ page }) => {
  if (shells.size === 0) return;
  const state: unknown = await (await page.request.get("/v1/state")).json();
  const listed: unknown = Reflect.get(Object(state), "shells");
  for (const shell of Array.isArray(listed) ? listed : []) {
    const id = String(Reflect.get(Object(shell), "id"));
    if (!shells.delete(id)) continue;
    const generation: unknown = Reflect.get(Object(shell), "generation");
    await post(page, `/v1/shells/${id}/close`, { generation, confirmBusy: true });
  }
});

/** Chooses `name` in the project list of `dialog` by its filter, which leaves focus on the button. */
async function chooseProject(page: Page, dialog: Locator, name: string): Promise<void> {
  const chosen = dialog.getByRole("button", { name: /^Project:/ });
  await chosen.click();
  await expect(dialog.getByRole("textbox", { name: "Filter projects" })).toBeFocused();
  await page.keyboard.type(name);
  await page.keyboard.press("Enter");
  await expect(chosen).toBeFocused();
  await expect(chosen).toContainText(name);
}

/** Holds each of the presets of `titles` to show whole from the preset list, which scrolls. */
async function expectWholeInView(dialog: Locator, ...titles: string[]): Promise<void> {
  for (const title of titles) {
    const row = dialog.locator(".start-agent-preset", {
      has: dialog.page().getByText(title, { exact: true }),
    });
    await expect(row).toBeInViewport({ ratio: 1 });
  }
}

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
  await expect(page.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  await expect(
    page.getByRole("navigation", { name: "Rail" }).locator('[aria-current="page"]'),
  ).toContainText(name);
  const started: unknown = await (await page.request.get("/v1/state")).json();
  expect(Reflect.get(Object(started), "agents")).toContainEqual(
    expect.objectContaining({ name, project: "", cwd: workDir() }),
  );

  // The folder it started in is offered to the next one.
  await page.getByRole("button", { name: "Start an agent" }).click();
  await dialog
    .getByRole("group", { name: "Recent" })
    .getByRole("button", { name: workDir(), exact: true })
    .click();
  await expect(dialog.getByRole("textbox", { name: "Directory" })).toHaveValue(workDir());
});

test("an agent is started in a project, as a Worker, in the project's folder", async ({ page }) => {
  const project = uniqueName("lark");
  const folder = join(workDir(), project);
  mkdirSync(folder);
  const made = await makeProject(page, folder);
  const { agentId } = await launchProbeIn(page, folder);
  await page.goto(appPage(`/agents/${agentId}`));
  await page.getByRole("button", { name: "Start an agent" }).click();
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  // The button is beside the project's agents, so the dialog opens on it.
  const chosen = dialog.getByRole("button", { name: /^Project:/ });
  await expect(chosen).toContainText(project);
  const plain = dialog.getByRole("radio", { name: /^Plain/ });
  await expect(plain).toBeChecked();
  await expectWholeInView(dialog, "Plain", "Lead");
  const list = dialog.locator(".start-agent-preset-list");
  expect(await list.evaluate((shown) => shown.scrollTop)).toBe(0);
  await chooseProject(page, dialog, "No project");
  await expect(dialog.getByRole("radio", { name: /^Plain/ })).toBeChecked();
  await expect(dialog.getByRole("radio", { name: /^Lead/ })).toBeEnabled();

  await chosen.click();
  await expect(dialog.getByRole("textbox", { name: "Filter projects" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(chosen).toBeFocused();
  await chooseProject(page, dialog, project);
  await expect(dialog.getByText(`Starts in ${folder}`)).toBeVisible();
  await expect(plain).toBeChecked();
  await dialog.getByText("Worker", { exact: true }).click();
  await expect(dialog.getByRole("radio", { name: /^Worker/ })).toBeChecked();

  await dialog.getByRole("button", { name: /^More/ }).click();
  const permissions = dialog.getByRole("radiogroup", { name: "Permissions" });
  await permissions.getByText("Plan only").click();
  await expect(permissions.getByRole("radio", { name: "Plan only" })).toBeChecked();

  const name = uniqueName("wren");
  await dialog.getByRole("textbox", { name: "Name" }).fill(name);
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0, { timeout: 20_000 });
  await expect(page).not.toHaveURL(new RegExp(agentId));
  const started: unknown = await (await page.request.get("/v1/state")).json();
  expect(Reflect.get(Object(started), "agents")).toContainEqual(
    expect.objectContaining({
      name,
      project,
      cwd: folder,
      labels: { role: "worker" },
      permissionMode: "plan",
    }),
  );
  await post(page, `/v1/projects/${made}/forget`, {});
});

/** Leaves a conversation of Claude Code's in `folder`, as it keeps them, titled `title`. */
function leaveConversation(folder: string, title: string): string {
  const id = crypto.randomUUID();
  const kept = join(daemonHome(), "claude", "projects", folder.replaceAll(/[^A-Za-z0-9]/g, "-"));
  mkdirSync(kept, { recursive: true });
  const lines = [
    { type: "user", sessionId: id, cwd: folder, message: { role: "user", content: "Hello" } },
    { type: "custom-title", customTitle: title, sessionId: id },
  ];
  writeFileSync(join(kept, `${id}.jsonl`), lines.map((l) => `${JSON.stringify(l)}\n`).join(""));
  return id;
}

test("an agent goes on from its folder's last conversation, which the dialog names", async ({
  page,
}) => {
  const folder = join(workDir(), uniqueName("lark"));
  mkdirSync(folder);
  const session = leaveConversation(folder, "Fix the parser");
  const { agentId } = await launchProbe(page);
  await page.goto(appPage(`/agents/${agentId}`));
  await page.getByRole("button", { name: "Start an agent" }).click();
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  await chooseProject(page, dialog, "No project");
  await dialog.getByRole("textbox", { name: "Directory" }).fill(folder);
  await dialog.getByRole("button", { name: /^More/ }).click();
  await expect(dialog.getByText(/^The last one: Fix the parser, /)).toBeVisible();
  await dialog.getByText("Continue the last one").click();
  // The first that Claude Code lists, whatever it is, after Default.
  const models = dialog.getByRole("combobox", { name: "Model" });
  await expect(models.getByRole("option").nth(1)).toBeAttached({ timeout: 15_000 });
  await models.selectOption({ index: 1 });
  const model = await models.inputValue();

  const asked = page.waitForRequest(
    (request) => request.method() === "POST" && request.url().endsWith("/v1/agents"),
  );
  await dialog.getByRole("button", { name: "Start", exact: true }).click();
  expect((await asked).postDataJSON()).toEqual(
    expect.objectContaining({ cwd: folder, session, model }),
  );
  await expect(dialog).toHaveCount(0, { timeout: 20_000 });
  await expect(page).not.toHaveURL(new RegExp(agentId));
});

test("Name and the chosen role show as the start dialog opens, on a laptop and a phone", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const { agentId } = await launchProbe(page);
  // Recent offers the folders of open shells, and its row is part of what has to fit.
  await openShell(page);
  await page.goto(appPage(`/agents/${agentId}`));
  await page.getByRole("button", { name: "Start an agent" }).click();
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  await chooseProject(page, dialog, "No project");
  // Both arrive after the dialog opens, and each takes room.
  await expect(dialog.getByRole("group", { name: "Recent" })).toBeVisible();
  await expect(dialog.getByRole("radio", { name: /^Worker/ })).toBeAttached();
  const plain = dialog.getByRole("radio", { name: /^Plain/ });
  await expect(plain).toBeChecked();

  for (const size of [
    { width: 1280, height: 800 },
    { width: 390, height: 844 },
  ]) {
    await page.setViewportSize(size);
    await expect(dialog.getByRole("textbox", { name: "Name" })).toBeInViewport({ ratio: 1 });
    await expect(plain).toBeInViewport({ ratio: 1 });
    await expect
      .poll(() =>
        dialog.locator(".dialog-body").evaluate((body) => body.scrollHeight - body.clientHeight),
      )
      .toBe(0);
  }

  // What More unfolds is brought into view, whole.
  await dialog.getByRole("button", { name: /^More/ }).click();
  const permissions = dialog.getByRole("radiogroup", { name: "Permissions" });
  await expect(permissions).toBeInViewport({ ratio: 1 });
  await dialog.getByRole("button", { name: /^Fewer options/ }).click();
  await expect(permissions).toHaveCount(0);

  // The project list takes more than the preset list can give, so the body scrolls, to More and the
  // space under it.
  await page.setViewportSize({ width: 1280, height: 600 });
  await dialog.getByRole("button", { name: /^Project:/ }).click();
  await expect(dialog.getByRole("textbox", { name: "Filter projects" })).toBeVisible();
  const end = await dialog.locator(".dialog-body").evaluate((body) => {
    body.scrollTop = body.scrollHeight;
    const last = body.querySelector(".start-agent-more button");
    const below = body.getBoundingClientRect().bottom - (last?.getBoundingClientRect().bottom ?? 0);
    return { scrolled: body.scrollTop > 0, below: Math.round(below) };
  });
  expect(end).toEqual({ scrolled: true, below: 16 });
});

/** Closes every agent of the run's daemon, those that other specs left open too. */
async function closeAllAgents(): Promise<void> {
  const home = daemonHome();
  await closeAgents(home, await closableAgents(home));
  await expect.poll(() => closableAgents(home)).toEqual([]);
}

/** Forgets every project, those that other specs left too. */
async function forgetProjects(page: Page): Promise<void> {
  for (const id of await projectIds(page)) {
    if (id !== NO_PROJECT) await post(page, `/v1/projects/${id}/forget`, {});
  }
}

for (const { device, size } of [
  { device: "a laptop", size: { width: 1280, height: 800 } },
  { device: "a phone", size: { width: 390, height: 844 } },
]) {
  test(`with no project, one is made from the switcher, gets a Lead, and stays once that has closed, on ${device}`, async ({
    page,
  }) => {
    await closeAllAgents();
    await forgetProjects(page);
    const project = uniqueName("Lark");
    const folder = join(workDir(), project);
    mkdirSync(folder);
    await page.setViewportSize(size);
    const openFleet = async () => {
      await page.goto(appPage("/needs-you"));
      if (device === "a phone") await page.getByRole("tab", { name: "Fleet" }).click();
    };

    await openFleet();
    await page.getByRole("button", { name: "+ New project" }).click();
    const form = page.getByRole("dialog", { name: "New project" });
    await expect(form.getByRole("textbox", { name: "Name" })).toBeFocused();
    await page.keyboard.type(project);
    const where = form.getByRole("textbox", { name: "Folder" });
    await where.fill(`${folder}/no-such-folder`);
    const letters = form.getByRole("textbox", { name: "Letters for short IDs" });
    await expect(letters).toHaveValue(/^[A-Z]{2,4}$/);
    const create = form.getByRole("button", { name: "Create project" });
    await create.click();
    await expect(where).toHaveAccessibleDescription(/does not exist/);
    await expect(where).toBeFocused();
    await where.fill(folder);
    await create.click();
    await expect(form).toHaveCount(0);

    await expect(page.getByText("No agents yet.")).toBeVisible();
    await expect(page.getByRole("button", { name: "Start an agent" })).toBeFocused();
    await page.keyboard.press("Enter");
    const dialog = page.getByRole("dialog", { name: "Start an agent" });
    await expect(dialog.getByRole("button", { name: /^Project:/ })).toContainText(project);
    await expect(dialog.getByText(`Starts in ${folder}`)).toBeVisible();
    await expectWholeInView(dialog, "Lead", "Worker");
    await dialog.getByText("Lead", { exact: true }).click();
    await expect(dialog.getByRole("radio", { name: /^Lead/ })).toBeChecked();
    await dialog.getByRole("button", { name: "Start", exact: true }).click();
    await expect(dialog).toHaveCount(0, { timeout: 20_000 });
    await expect(page).toHaveURL(/\/agents\/agent_[0-9a-f]+$/);
    const started: unknown = await (await page.request.get("/v1/state")).json();
    expect(Reflect.get(Object(started), "agents")).toContainEqual(
      expect.objectContaining({ project, cwd: folder, labels: { role: "lead" } }),
    );

    await closeAllAgents();
    const other = uniqueName("Wren");
    await post(page, "/v1/projects", { name: other, folder });
    await openFleet();
    const switchTo = async (from: string, to: string) => {
      await page.getByRole("button", { name: `Project: ${from}` }).click();
      const switcher = page.getByRole("dialog", { name: "Switch project" });
      await switcher.getByRole("button", { name: `${to} No agents yet` }).click();
      await expect(switcher).toHaveCount(0);
      await expect(page.getByRole("button", { name: `Project: ${to}` })).toBeVisible();
      await expect(page.getByText("No agents yet.")).toBeVisible();
    };
    await switchTo(project, other);
    await switchTo(other, project);
  });
}
