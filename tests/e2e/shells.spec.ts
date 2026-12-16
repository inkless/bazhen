import type { Locator, Page } from "@playwright/test";
import { expect, launch, patchState, screen, status, test, workspaceState } from "./page.ts";
import { workDir } from "./env.ts";

const workspace = (page: Page) => page.getByRole("article", { name: "agent" });
const dock = (page: Page) => workspace(page).getByRole("region", { name: "shells" });
const pane = (page: Page) => dock(page).getByRole("article", { name: /^shell / });

/** The shells the daemon has, oldest first, as the page's own state read gives them. */
const shellIds = (page: Page) =>
  page.evaluate(async () => {
    const state: unknown = await (await fetch("/v1/state")).json();
    const shells: unknown = Reflect.get(Object(state), "shells");
    return Array.isArray(shells)
      ? shells.map((s: unknown) => String(Reflect.get(Object(s), "id")))
      : [];
  });

/** What runs in a shell's foreground, by name, as the page's own state read gives it. */
const foregroundOf = (page: Page, shellId: string) =>
  page.evaluate(async (id) => {
    const state: unknown = await (await fetch("/v1/state")).json();
    const shells: unknown = Reflect.get(Object(state), "shells");
    const found: unknown = Array.isArray(shells)
      ? shells.find((s: unknown) => Reflect.get(Object(s), "id") === id)
      : undefined;
    const command: unknown = Reflect.get(
      Object(Reflect.get(Object(found), "foreground")),
      "command",
    );
    return typeof command === "string" ? command : null;
  }, shellId);

/** Where an element starts across the page, and where its middle is. */
async function boxOf(element: Locator) {
  const box = await element.boundingBox();
  if (box === null) throw new Error("the element isn't on the page");
  return box;
}
const leftOf = async (element: Locator) => (await boxOf(element)).x;
const middleOf = async (element: Locator) => {
  const box = await boxOf(element);
  return box.x + box.width / 2;
};

/** Every shell open the page sends, as it sends them. */
function shellOpens(page: Page): string[] {
  const opens: string[] = [];
  page.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/v1/shells") opens.push(r.url());
  });
  return opens;
}

/** Opens a shell beside the agent from its dock and answers the new shell's id. */
async function openBeside(page: Page): Promise<string> {
  const before = await shellIds(page);
  await dock(page).getByRole("button", { name: "+ Shell here" }).click();
  await expect.poll(async () => (await shellIds(page)).length).toBe(before.length + 1);
  const shellId = String((await shellIds(page)).find((id) => !before.includes(id)));
  // Until its prompt draws, a login shell may still be running its profile in the foreground,
  // which a close counts as busy; the dock shows the new shell, so its prompt can be waited for.
  await expect.poll(() => screen(page, shellId), { timeout: 15_000 }).toMatch(/[$#%>] *$/m);
  return shellId;
}

/**
 * Types a line into a shell's terminal, as a person would at its prompt: the click that takes it
 * over is not sent to it, so typing waits until this view drives it.
 */
async function typeLine(page: Page, line: string, terminal = pane(page)): Promise<void> {
  await terminal.locator(".xterm-screen").click();
  await expect(status(terminal)).toHaveText("Driving");
  await page.keyboard.type(line);
  await page.keyboard.press("Enter");
}

test("opens a shell beside an agent, runs a command in it, and closes it, asking while one runs", async ({
  page,
}) => {
  await launch(page);
  const shellId = await openBeside(page);
  await typeLine(page, "echo hello-$((40+2))");
  await expect.poll(() => screen(page, shellId), { timeout: 15_000 }).toContain("hello-42");

  await typeLine(page, "sleep 300");
  await expect(dock(page).getByRole("tab")).toContainText("sleep", { timeout: 15_000 });
  await pane(page).getByRole("button", { name: "Close…" }).click();
  const confirm = page.getByRole("alertdialog", { name: "Close shell" });
  await expect(confirm).toContainText("sleep is running");
  await confirm.getByRole("button", { name: "Close anyway" }).click();
  await expect(dock(page).getByRole("tab")).toHaveCount(0);
  expect(await shellIds(page)).not.toContain(shellId);
});

test("closes an agent with its shells, but for the one kept, which goes on standalone", async ({
  page,
}) => {
  const agentId = await launch(page);
  const closing = await openBeside(page);
  const kept = await openBeside(page);
  await workspace(page).getByRole("button", { name: "Close agent…" }).click();
  const confirm = page.getByRole("alertdialog", { name: "Close agent" });
  const keep = confirm.getByRole("checkbox");
  await expect(keep).toHaveCount(2);
  await keep.last().check();
  const answer = page.waitForResponse((r) => r.url().endsWith(`/v1/agents/${agentId}/close`));
  await confirm.getByRole("button", { name: "Close agent" }).click();
  const response = await answer;
  expect([response.status(), await response.text()]).toEqual([200, expect.any(String)]);
  // The daemon is the whole run's, so other tests' shells may be listed too.
  await expect
    .poll(
      async () => {
        const ids = await shellIds(page);
        return [ids.includes(closing), ids.includes(kept)];
      },
      { timeout: 15_000 },
    )
    .toEqual([false, true]);
});

test("refuses an agent close that would end a program started after its dialog opened", async ({
  page,
  browser,
}) => {
  const agentId = await launch(page);
  const shellId = await openBeside(page);
  await workspace(page).getByRole("button", { name: "Close agent…" }).click();
  const confirm = page.getByRole("alertdialog", { name: "Close agent" });
  await expect(confirm).not.toContainText("is running");

  // Another device starts a program in the shell while this one's dialog is open.
  const other = await (await browser.newContext()).newPage();
  await other.goto(`/#/agent/${agentId}`);
  await typeLine(other, "sleep 300");
  await expect.poll(() => foregroundOf(page, shellId), { timeout: 15_000 }).toBe("sleep");

  const answer = page.waitForResponse((r) => r.url().endsWith(`/v1/agents/${agentId}/close`));
  await confirm.getByRole("button", { name: "Close agent" }).click();
  const response = await answer;
  expect([response.status(), await response.json()]).toMatchObject([
    409,
    { error: "busy", busy: [{ terminalId: shellId, program: "sleep" }] },
  ]);
  await expect(page.getByRole("alert")).toContainText("sleep");
  expect(await shellIds(page)).toContain(shellId);
});

test("forgets the shells ticked to keep when its close dialog is cancelled", async ({ page }) => {
  await launch(page);
  await openBeside(page);
  const trigger = workspace(page).getByRole("button", { name: "Close agent…" });
  const confirm = page.getByRole("alertdialog", { name: "Close agent" });
  await trigger.click();
  await confirm.getByRole("checkbox").check();
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await trigger.click();
  await expect(confirm.getByRole("checkbox")).not.toBeChecked();
});

test('opens one shell however fast "+ Shell here" is tapped twice', async ({ page }) => {
  await launch(page);
  const opens = shellOpens(page);
  const first = page.waitForResponse((r) => new URL(r.url()).pathname === "/v1/shells");
  await dock(page).getByRole("button", { name: "+ Shell here" }).dblclick();
  await first;
  await expect(dock(page).getByRole("tab")).toHaveCount(1);
  expect(opens).toHaveLength(1);
});

test("opens a standalone shell from the rail, in the directory asked for", async ({ page }) => {
  await page.goto("/");
  const rail = page.getByRole("region", { name: "standalone shells" });
  await rail.getByRole("button", { name: "+ New" }).click();
  await rail.getByPlaceholder("~").fill(workDir());
  await rail.getByRole("button", { name: "Open" }).click();
  await expect.poll(() => new URL(page.url()).hash).toMatch(/^#\/shell\//);
  const shellId = new URL(page.url()).hash.replace("#/shell/", "");
  await typeLine(page, "pwd", page.getByRole("article", { name: /^shell / }));
  await expect.poll(() => screen(page, shellId), { timeout: 15_000 }).toContain(workDir());
});

test("keeps a shell kept from a closing agent in the rail, and opens it there", async ({
  page,
}) => {
  const agentId = await launch(page);
  const kept = await openBeside(page);
  // The rail groups shells by directory, in the directories' order: the kept shell is in the
  // work directory's group.
  const rows = page
    .getByRole("region", { name: "standalone shells" })
    .locator(":scope > div")
    .filter({ has: page.getByRole("heading", { level: 3, name: workDir(), exact: true }) })
    .locator("button.agent");
  const before = await rows.count();
  await workspace(page).getByRole("button", { name: "Close agent…" }).click();
  const confirm = page.getByRole("alertdialog", { name: "Close agent" });
  await confirm.getByRole("checkbox").check();
  const answer = page.waitForResponse((r) => r.url().endsWith(`/v1/agents/${agentId}/close`));
  await confirm.getByRole("button", { name: "Close agent" }).click();
  expect((await answer).status()).toBe(200);
  // Standalone now, so listed in the rail, newest last, once a state read shows it: while the
  // agent may still be closing. An agent that ends leaves the fleet, and the shells under it move
  // up a row, so the click waits for this agent to read closed and for no agent to be closing.
  await expect(workspaceState(page, "closed")).toBeVisible({ timeout: 10_000 });
  await expect(
    page.getByRole("list", { name: "agents" }).getByText("closing", { exact: true }),
  ).toHaveCount(0, { timeout: 10_000 });
  await expect(rows).toHaveCount(before + 1);
  await rows.last().click();
  await expect.poll(() => new URL(page.url()).hash).toBe(`#/shell/${kept}`);
  await expect(page.getByRole("article", { name: /^shell / })).toBeVisible();
});

test("keeps where the dock sits on this device, across a reload, beside the agent's TUI", async ({
  page,
}) => {
  await launch(page);
  await openBeside(page);
  const right = dock(page).getByRole("button", { name: "Dock right" });
  await right.click();
  await page.reload();
  await expect(right).toHaveAttribute("aria-pressed", "true");
  const tui = workspace(page).getByRole("region", { name: "terminal" }).first();
  expect(await leftOf(dock(page))).toBeGreaterThan(await middleOf(tui));
});

test("hides the dock's shells until asked, and streams none meanwhile", async ({ page }) => {
  await launch(page);
  await openBeside(page);
  const hide = dock(page).getByRole("button", { name: "Hide shells" });
  await expect(hide).toHaveAttribute("aria-expanded", "true");
  await hide.click();
  await expect(dock(page).getByRole("tab")).toHaveCount(0);
  await expect(dock(page).getByRole("region", { name: "terminal" })).toHaveCount(0);
  await dock(page).getByRole("button", { name: "Show shells (1)" }).click();
  await expect(dock(page).getByRole("tab")).toHaveCount(1);
});

test("says a shell is no longer open for a link to one, with a way back", async ({ page }) => {
  await page.goto("/#/shell/term_0190000000007000800000000000dead");
  await expect(page.getByText("This shell is no longer open.")).toBeVisible();
  await page.getByRole("button", { name: "Back to the fleet" }).click();
  await expect(page.getByRole("list", { name: "fleet overview" })).toBeVisible();
});

/**
 * Shows the page the shell `shellId` lost, as after a reboot, with a line kept to retype while
 * `retypeable` says so.
 */
async function showLost(page: Page, shellId: string, retypeable: () => boolean): Promise<void> {
  const lost = (s: unknown) =>
    Reflect.get(Object(s), "id") === shellId
      ? {
          ...Object(s),
          state: "lost",
          commands: ["close", "restart", "rename"],
          retypeable: retypeable(),
        }
      : s;
  await patchState(page, (state) => {
    const shells: unknown = Reflect.get(state, "shells");
    return { ...state, shells: Array.isArray(shells) ? shells.map(lost) : shells };
  });
}

test("offers to retype a lost shell's last command only where its integration kept one", async ({
  page,
}) => {
  await launch(page);
  const shellId = await openBeside(page);
  let retypeable = false;
  await showLost(page, shellId, () => retypeable);
  const sent: unknown[] = [];
  await page.route(`**/v1/shells/${shellId}/restart`, async (route) => {
    sent.push(route.request().postDataJSON());
    await route.fulfill({ json: { terminalId: shellId, eventIds: [1] } });
  });
  const restart = pane(page).getByRole("button", { name: "Restart", exact: true });
  const retype = pane(page).getByRole("button", { name: "Restart and retype last command" });

  await page.reload();
  await expect(restart).toBeVisible();
  await expect(retype).toHaveCount(0);

  retypeable = true;
  await page.reload();
  await retype.click();
  await restart.click();
  await expect.poll(() => sent.length).toBe(2);
  expect(sent).toEqual([
    { idempotencyKey: expect.any(String), generation: 0, retype: true },
    { idempotencyKey: expect.any(String), generation: 0 },
  ]);
});
