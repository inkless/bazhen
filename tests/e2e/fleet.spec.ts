import { mkdirSync } from "node:fs";
import { basename, join } from "node:path";
import { workDir } from "./env.ts";
import type { Page } from "@playwright/test";
import {
  appPage,
  expect,
  generationOf,
  giveAgentTranscript,
  kill,
  launch,
  makeProject,
  projectIds,
  screen,
  test,
  uniqueName,
  post,
  get,
  newContext,
} from "./page.ts";
import { launchProbe, launchProbeIn } from "./probe.ts";
import { closeOpenedShells, input, openShell, PROMPT, run } from "./shell-page.ts";

// Wide enough for the rail, the agent and its Details side by side.
test.use({ viewport: { width: 1600, height: 900 } });

test.afterEach(({ page }) => closeOpenedShells(page));

test("an agent is listed in the rail, opened and renamed from there, and leaves it once closed, its page still open", async ({
  page,
}) => {
  const { agentId } = await launchProbe(page);
  await page.goto(appPage("/needs-you"));
  const rail = page.getByRole("navigation", { name: "Rail" });
  const line = rail.locator(`[data-agent="${agentId}"]`);
  const button = line.getByRole("button");
  await expect(line.locator(".agent-line-word")).toHaveText(/\w/);

  await button.click();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await expect(button).toHaveAttribute("aria-current", "page");
  await expect(page.getByRole("textbox", { name: "Terminal input" })).toBeFocused();

  const name = uniqueName("wren");
  await button.focus();
  await page.keyboard.press("F2");
  await expect(rail.getByRole("textbox", { name: "Name" })).toBeFocused();
  await page.keyboard.press("Control+A");
  await page.keyboard.type(name);
  await page.keyboard.press("Enter");
  await expect(line).toContainText(name);
  await expect(button).toBeFocused();

  const details = page.getByRole("complementary", { name: "Details" });
  await details.getByRole("button", { name: "Close…" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Close agent" }).click();
  await expect(line).toHaveCount(0, { timeout: 20_000 });
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await expect(details).toContainText(name);
  await expect(details.getByRole("button", { name: "Rename" })).toHaveCount(0);
});

/** The shells the daemon has, by id, each with what runs in it. */
async function shellsNow(page: Page): Promise<Map<string, unknown>> {
  const state: unknown = await (await get(page, "/v1/state")).json();
  const listed: unknown = Reflect.get(Object(state), "shells");
  return new Map(
    (Array.isArray(listed) ? listed : []).map((shell: unknown) => [
      String(Reflect.get(Object(shell), "id")),
      Reflect.get(Object(Reflect.get(Object(shell), "foreground")), "command"),
    ]),
  );
}

/** Opens the agent's page and its close dialog, once that lists `shells` shells. */
async function openClose(page: Page, agentId: string, shells: number) {
  await page.goto(appPage(`/agents/${agentId}`));
  const details = page.getByRole("complementary", { name: "Details" });
  // By its name, as a refusal's toast is an alert dialog too.
  const confirm = page.getByRole("alertdialog", { name: /^Close .*\?$/ });
  await details.getByRole("button", { name: "Close…" }).click();
  await expect(confirm.getByRole("checkbox")).toHaveCount(shells);
  return { details, confirm };
}

test("an agent closes with its shells, but for the one kept, which goes on standalone", async ({
  page,
}) => {
  const { agentId } = await launchProbe(page);
  const closing = await openShell(page, { linkedAgentId: agentId });
  const kept = await openShell(page, { linkedAgentId: agentId });
  const label = uniqueName("kept");
  await post(page, `/v1/shells/${kept}/rename`, { name: label });
  const { confirm } = await openClose(page, agentId, 2);
  await confirm.getByText(`Keep ${label}`).click();
  await expect(confirm.getByRole("checkbox", { name: `Keep ${label}` })).toBeChecked();
  await confirm.getByRole("button", { name: "Close agent" }).click();
  await expect
    .poll(
      async () => {
        const now = await shellsNow(page);
        return [now.has(closing), now.has(kept)];
      },
      { timeout: 15_000 },
    )
    .toEqual([false, true]);
  await page.goto(appPage(`/shells/${kept}`));
  await expect(page.getByRole("main")).toContainText("Standalone shell");
});

test("an agent isn't closed over a program started in its shell since the dialog opened", async ({
  page,
  browser,
}) => {
  const { agentId } = await launchProbe(page);
  const shellId = await openShell(page, { linkedAgentId: agentId });
  // Another device's view, whose shell is at its prompt before the dialog reads what runs in it.
  const other = await (await newContext(browser)).newPage();
  await other.goto(appPage(`/shells/${shellId}`));
  await expect.poll(() => screen(other, shellId), { timeout: 15_000 }).toMatch(PROMPT);
  const { details, confirm } = await openClose(page, agentId, 1);
  await expect(confirm).not.toContainText("is running");

  await input(other).focus();
  await run(other, "sleep 300");
  await expect
    .poll(async () => (await shellsNow(page)).get(shellId), { timeout: 15_000 })
    .toBe("sleep");

  const answer = page.waitForResponse((r) => r.url().endsWith(`/v1/agents/${agentId}/close`));
  await confirm.getByRole("button", { name: "Close agent" }).click();
  const response = await answer;
  expect([response.status(), await response.json()]).toMatchObject([
    409,
    { error: "busy", busy: [{ terminalId: shellId, program: "sleep" }] },
  ]);
  expect((await shellsNow(page)).has(shellId)).toBe(true);
  // Asked again, it names the program the refusal found.
  await details.getByRole("button", { name: "Close…" }).click();
  await expect(confirm).toContainText("sleep is running");
  await other.context().close();
});

test("an agent whose process ended is respawned from its page, onto a fresh terminal", async ({
  page,
}) => {
  const agentId = await launch(page, uniqueName("respawn"));
  await kill(page, agentId);
  const stateOf = async () => {
    const state: unknown = await (await get(page, "/v1/state")).json();
    const agents: unknown = Reflect.get(Object(state), "agents");
    const found: unknown = Array.isArray(agents)
      ? agents.find((agent: unknown) => Reflect.get(Object(agent), "id") === agentId)
      : undefined;
    return Reflect.get(Object(found), "state");
  };
  await expect.poll(stateOf, { timeout: 10_000 }).toBe("exited");
  // It never reached a model; given a conversation, its session can be resumed. That one is no real
  // one, so the new process says so and ends: what is tested is that it ran in the page's terminal.
  await giveAgentTranscript(agentId);
  await page.goto(appPage(`/agents/${agentId}`));
  const details = page.getByRole("complementary", { name: "Details" });
  const respawn = details.getByRole("button", { name: "Respawn" });
  await respawn.click();
  await expect.poll(() => generationOf(page, agentId), { timeout: 20_000 }).toBe(1);
  await expect
    .poll(() => screen(page), { timeout: 20_000 })
    .toContain("No conversation found with session ID");
});

test("a running agent at work is restarted from its page once that is confirmed", async ({
  page,
}) => {
  const agentId = await launch(page, uniqueName("restart"));
  // The hook that gives it a conversation to resume starts a turn that never ends.
  await giveAgentTranscript(agentId);
  await page.goto(appPage(`/agents/${agentId}`));
  const details = page.getByRole("complementary", { name: "Details" });
  await details.getByRole("button", { name: "Restart…" }).click();
  const confirm = page.getByRole("alertdialog", { name: /^Restart .*\?$/ });
  await expect(confirm).toContainText("It is at work. What it is doing stops");
  expect(await generationOf(page, agentId)).toBe(0);
  const answer = page.waitForResponse((r) => r.url().endsWith(`/v1/agents/${agentId}/restart`));
  await confirm.getByRole("button", { name: "Restart" }).click();
  expect((await answer).status()).toBe(200);
  await expect.poll(() => generationOf(page, agentId), { timeout: 20_000 }).toBe(1);
});

/** A folder of its own for a project, its name `name` and then what no other test's has. */
function projectDir(name: string): string {
  const dir = join(workDir(), uniqueName(name));
  mkdirSync(dir);
  return dir;
}

test("the rail keeps to one project, switched from the top bar and kept over a reload", async ({
  page,
}) => {
  const dir = projectDir("fernhill");
  const there = basename(dir);
  const made = await makeProject(page, dir);
  const { agentId: first } = await launchProbe(page);
  const { agentId: second } = await launchProbeIn(page, dir);
  await page.goto(appPage(`/agents/${first}`));
  const rail = page.getByRole("navigation", { name: "Rail" });
  const line = (id: string) => rail.locator(`[data-agent="${id}"]`);
  const switcher = page.getByRole("banner").getByRole("button", { name: /^Project: / });
  await expect(switcher).toHaveAccessibleName(/^Project: No project /);
  await expect(line(first)).toBeVisible();
  await expect(line(second)).toHaveCount(0);

  await switcher.click();
  await expect(page.getByRole("searchbox", { name: "Filter projects" })).toBeFocused();
  await page.keyboard.type(there);
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(new RegExp(`/agents/${second}$`));
  await expect(page.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  await expect(line(second)).toBeVisible();
  await expect(line(first)).toHaveCount(0);

  await page.keyboard.press("Control+Shift+Semicolon");
  await expect(page).toHaveURL(new RegExp(`/agents/${first}$`));
  await expect(line(first)).toBeVisible();
  await page.keyboard.press("Control+Shift+Semicolon");
  await expect(page).toHaveURL(new RegExp(`/agents/${second}$`));

  await page.goto(appPage("/needs-you"));
  await expect(switcher).toHaveAccessibleName(new RegExp(`^Project: ${there} 1 agent$`));
  await expect(line(second)).toBeVisible();
  await page.keyboard.press("Control+Shift+ArrowDown");
  await expect(page).toHaveURL(new RegExp(`/agents/${second}$`));
  await post(page, `/v1/projects/${made}/forget`, {});
});

/** Makes the folder `dir` a project, before every other, and answers its name. */
async function makeFirst(page: Page, dir: string): Promise<string> {
  const [first] = await projectIds(page);
  await post(page, `/v1/projects/${await makeProject(page, dir)}/move`, { before: first });
  return basename(dir);
}

test("a key switches to the project at its place, typing nothing in the terminal, and Settings changes the place", async ({
  page,
}) => {
  const [aspenDir, birchDir] = [projectDir("aspen"), projectDir("birch")];
  const aspen = await makeFirst(page, aspenDir);
  const birch = await makeFirst(page, birchDir);
  const { agentId: inBirch } = await launchProbeIn(page, birchDir);
  const program = await launchProbeIn(page, aspenDir);
  await page.goto(appPage(`/agents/${program.agentId}`));
  const terminal = page.getByRole("textbox", { name: "Terminal input" });
  const switcher = page.getByRole("banner").getByRole("button", { name: /^Project: / });
  await terminal.focus();
  await expect(switcher).toHaveAccessibleName(`Project: ${aspen} 1 agent`);

  const since = program.mark();
  await page.keyboard.down("Control");
  await page.keyboard.down("Shift");
  const held = page.locator(".project-held > li");
  await expect(held.first()).toContainText("All projects");
  await expect(held.nth(1)).toContainText(birch);
  await expect(held.nth(2)).toContainText(aspen);
  await page.keyboard.press("Digit1");
  await expect(held).toHaveCount(0);
  await page.keyboard.up("Shift");
  await page.keyboard.up("Control");
  await expect(page).toHaveURL(new RegExp(`/agents/${inBirch}$`));
  await expect(switcher).toHaveAccessibleName(`Project: ${birch} 1 agent`);
  await expect(terminal).toBeFocused();
  await page.keyboard.press("Control+Shift+Digit2");
  await expect(page).toHaveURL(new RegExp(`/agents/${program.agentId}$`));
  await expect(terminal).toBeFocused();
  // Typed after both keys, so it comes after anything they sent. Focus is reported as it moves.
  await page.keyboard.type("x");
  await expect.poll(() => program.received(since)).toMatch(/78$/);
  expect(program.received(since).replaceAll(/1b5b(?:49|4f)/g, "")).toBe("78");
  await page.keyboard.press("Control+Shift+Digit1");
  await expect(switcher).toHaveAccessibleName(`Project: ${birch} 1 agent`);

  await page.goto(appPage("/settings"));
  const places = page.getByRole("region", { name: "Projects" }).getByRole("listitem");
  await expect(places.first()).toContainText(birch);
  const before = await projectIds(page);
  await page.getByRole("button", { name: "Reorder" }).click();
  await page.getByRole("button", { name: `Move ${aspen} up` }).click();
  await expect(places.first()).toContainText(aspen);
  await expect.poll(() => projectIds(page)).toEqual([before[1], before[0], ...before.slice(2)]);
  // Its dialog lists them as the keys go, by what the daemon last pushed.
  await switcher.click();
  const dialog = page.getByRole("dialog", { name: "Switch project" });
  await expect(dialog.getByRole("listitem").nth(1)).toContainText(aspen);
  await page.keyboard.press("Control+Shift+Digit1");
  await expect(dialog).toHaveCount(0);
  await expect(switcher).toHaveAccessibleName(`Project: ${aspen} 1 agent`);
  for (const name of [aspen, birch]) await post(page, `/v1/projects/${name}/forget`, {});
});

test("Mod+0 shows all projects' agents, which Mod+↓ goes through from one project to the next, over a reload too", async ({
  page,
}) => {
  const [aspenDir, birchDir] = [projectDir("aspen"), projectDir("birch")];
  const aspen = await makeFirst(page, aspenDir);
  const birch = await makeFirst(page, birchDir);
  const { agentId: inAspen } = await launchProbeIn(page, aspenDir);
  const { agentId: inBirch } = await launchProbeIn(page, birchDir);
  await page.goto(appPage(`/agents/${inBirch}`));
  const rail = page.getByRole("navigation", { name: "Rail" });
  const agentIn = (project: string) =>
    rail.getByRole("list", { name: project, exact: true }).locator("[data-agent]");
  const switcher = page.getByRole("banner").getByRole("button", { name: /^Project: / });
  const terminal = page.getByRole("textbox", { name: "Terminal input" });
  await expect(switcher).toHaveAccessibleName(`Project: ${birch} 1 agent`);
  await terminal.focus();

  await page.keyboard.press("Control+Shift+Digit0");
  await expect(switcher).toHaveAccessibleName(/^Project: All projects /);
  await expect(page).toHaveURL(new RegExp(`/agents/${inBirch}$`));
  await expect(agentIn(birch)).toHaveAttribute("data-agent", inBirch);
  await expect(agentIn(aspen)).toHaveAttribute("data-agent", inAspen);
  await page.keyboard.press("Control+Shift+ArrowDown");
  await expect(page).toHaveURL(new RegExp(`/agents/${inAspen}$`));
  await expect(terminal).toBeFocused();

  await page.reload();
  await expect(switcher).toHaveAccessibleName(/^Project: All projects /);
  for (const name of [aspen, birch]) await post(page, `/v1/projects/${name}/forget`, {});
});

for (const { width, hints } of [
  { width: 600, hints: 0 },
  { width: 840, hints: 1 },
  { width: 1200, hints: 5 },
]) {
  test(`a long project name is cut to fit a top bar ${width}px wide, with ${hints} of its keys`, async ({
    page,
  }) => {
    const dir = projectDir("a-project-with-a-name-far-too-long-for-the-bar");
    const made = await makeProject(page, dir);
    await launchProbeIn(page, dir);
    await page.setViewportSize({ width, height: 900 });
    await page.goto(appPage("/tasks"));
    const bar = page.getByRole("banner");
    const switcher = bar.getByRole("button", { name: /^Project: / });
    await expect(switcher).toBeInViewport({ ratio: 1 });
    await expect(bar.getByRole("button", { name: "Keys" })).toBeInViewport({ ratio: 1 });
    await expect(bar.getByRole("link", { name: "Settings" })).toBeInViewport({ ratio: 1 });
    await expect(bar.locator("kbd").filter({ visible: true })).toHaveCount(hints);
    const [name, cut, next] = await Promise.all([
      switcher.locator(".project-switcher-name").boundingBox(),
      switcher.boundingBox(),
      bar.getByRole("link", { name: /^Needs you/ }).boundingBox(),
    ]);
    // Room for some 11 letters, enough to tell one project from another.
    expect(name?.width ?? 0).toBeGreaterThan(80);
    expect((cut?.x ?? 0) + (cut?.width ?? 0)).toBeLessThanOrEqual(next?.x ?? 0);
    await post(page, `/v1/projects/${made}/forget`, {});
  });
}

test("Mod+↓ opens the rail's first agent from a page of no agent, with the rail hidden", async ({
  page,
}) => {
  await launchProbe(page);
  await page.goto(appPage("/needs-you"));
  const rail = page.getByRole("navigation", { name: "Rail" });
  const first = rail.locator("[data-agent]").first();
  await expect(first).toBeVisible();
  const id = await first.getAttribute("data-agent");
  await page.keyboard.press("Control+Shift+KeyB");
  await expect(rail).toHaveCount(0);
  await page.keyboard.press("Control+Shift+ArrowDown");
  await expect(page).toHaveURL(new RegExp(`/agents/${id}$`));
});
