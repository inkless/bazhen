import type { Browser, Locator, Page } from "@playwright/test";
import { launchProbe } from "./probe.ts";
import { appPage, expect, test } from "./page.ts";
import { closeLater, closeOpenedShells, input, openShell, probe } from "./shell-page.ts";

// On a computer, opening an agent or a shell puts focus in its terminal, and the key that opened it
// never reaches the program: an agent may be asking a question that Enter answers.

test.afterEach(({ page }) => closeOpenedShells(page));

const rail = (page: Page) => page.getByRole("navigation", { name: "Rail" });
const agentLine = (page: Page, id: string) =>
  rail(page).locator(`[data-agent="${id}"]`).getByRole("button").first();
const dock = (page: Page) => page.getByRole("complementary", { name: "Shells for this agent" });
const own = (page: Page) => page.locator(".docked-room-main");
const typing = (pane: Locator) => pane.getByRole("textbox", { name: "Terminal input" });

/** The input of the terminal of `id`, wherever it is drawn. */
const inputOf = (page: Page, id: string) =>
  page.locator(`.terminal-host[data-terminal-id="${id}"]`).getByRole("textbox");

/** Holds `key` down on what has focus: a press, then its repeats, once `drawn` holds. */
async function hold(page: Page, key: string, drawn: () => Promise<void>) {
  await page.keyboard.down(key);
  await drawn();
  for (let n = 0; n < 5; n++) await page.keyboard.down(key);
  await page.keyboard.up(key);
}

test("Enter held on a shell's line opens it and focuses its terminal, and sends it nothing", async ({
  page,
}) => {
  const { id, mark, received } = await probe(page);
  await page.getByRole("banner").getByRole("link", { name: "Tasks", exact: true }).click();
  await expect(page).toHaveURL(/\/tasks$/);
  const before = mark();
  await rail(page).locator(`a[href="/shells/${id}"]`).focus();
  await hold(page, "Enter", () => expect(input(page)).toBeFocused());
  // Pressed anew it is the person's own, and it is all the program gets.
  await page.keyboard.press("Enter");
  await expect.poll(() => received(before)).toMatch(/0d$/);
  expect(received(before).match(/0d/g)).toHaveLength(1);
});

test("a new shell of the rail's takes focus, and none from someone who typed since", async ({
  page,
}) => {
  await page.goto(appPage("/tasks"));
  const made = rail(page).getByRole("button", { name: "New shell" });
  const opened = async () => {
    await expect(page).toHaveURL(/\/shells\/term_[0-9a-f]+$/);
    closeLater(page.url().split("/").at(-1) ?? "");
    await expect(input(page)).toBeAttached();
  };
  await made.click();
  await opened();
  await expect(input(page)).toBeFocused();
  await page.getByRole("banner").getByRole("link", { name: "Tasks", exact: true }).click();
  const { promise: held, resolve: answer } = Promise.withResolvers<void>();
  await page.route("**/v1/shells", async (route) => {
    await held;
    await route.continue();
  });
  await made.click();
  await page.keyboard.press("Shift");
  answer();
  await opened();
  await expect(input(page)).not.toBeFocused();
});

test("Go to, a click and the keys for the next and the last agent focus the agent opened", async ({
  page,
}) => {
  const opened = await launchProbe(page);
  const first = opened.agentId;
  const { agentId: second } = await launchProbe(page);
  const lands = async (id: string) => {
    await expect(page).toHaveURL(new RegExp(`/agents/${id}$`));
    await expect(typing(own(page))).toBeFocused();
  };
  await agentLine(page, first).click();
  await lands(first);
  await agentLine(page, second).click();
  await lands(second);
  await page.keyboard.press("Control+Shift+Semicolon");
  await lands(first);
  // From the line of the agent open now, where Enter would open that one again.
  await agentLine(page, first).focus();
  await page.keyboard.press("Control+Shift+Semicolon");
  await lands(second);

  // Enter held in Go to: it closes, and the agent gets focus but none of the repeats.
  const before = opened.mark();
  await page.getByRole("banner").getByRole("button", { name: "Go to" }).click();
  const goTo = page.getByRole("dialog", { name: "Go to" });
  await goTo.getByRole("textbox", { name: "Go to" }).pressSequentially("@");
  const row = goTo.locator(`[data-key="agent:${first}"]`);
  await expect(row).toBeVisible();
  while ((await row.getAttribute("data-focused")) === null) await page.keyboard.press("ArrowDown");
  await hold(page, "Enter", () => lands(first));
  await page.keyboard.press("z");
  await expect.poll(() => opened.received(before)).toMatch(/7a$/);
  expect(opened.received(before)).not.toContain("0d");
});

test("Enter held on an action of Go to never reaches the agent focus goes back to", async ({
  page,
}) => {
  const program = await launchProbe(page);
  await typing(own(page)).focus();
  const before = program.mark();
  const { promise: held, resolve: answer } = Promise.withResolvers<void>();
  await page.route("**/v1/shells", async (route) => {
    await held;
    await route.continue();
  });
  // By its key, so that closing it puts focus back in the terminal.
  await page.keyboard.press("Control+Shift+KeyK");
  const goTo = page.getByRole("dialog", { name: "Go to" });
  await goTo.getByRole("textbox", { name: "Go to" }).pressSequentially("new shell in this agent");
  await expect(goTo.locator('[data-key="action:shell.new"][data-focused]')).toBeVisible();
  // The shell isn't open yet, so the repeats come with focus back in the agent's terminal.
  await hold(page, "Enter", () => expect(typing(own(page))).toBeFocused());
  await page.keyboard.press("z");
  await expect.poll(() => program.received(before)).toMatch(/7a$/);
  expect(program.received(before)).not.toContain("0d");
  answer();
  const made = dock(page).getByRole("tab");
  await expect(made).toHaveCount(1, { timeout: 15_000 });
  closeLater((await made.getAttribute("data-key")) ?? "");
});

test("an agent's line keeps focus while the arrows, J and K move along the list", async ({
  page,
}) => {
  const { agentId } = await launchProbe(page);
  await launchProbe(page);
  await agentLine(page, agentId).focus();
  for (const key of ["ArrowDown", "ArrowUp", "j", "k"]) {
    await page.keyboard.press(key);
    await expect(rail(page).locator(":focus")).toHaveCount(1);
  }
});

test("a page load, a reload and Back leave focus out of the terminal", async ({ page }) => {
  const { agentId } = await launchProbe(page);
  const drawn = () => expect(input(page)).toBeAttached();
  await page.goto(appPage(`/agents/${agentId}`));
  await drawn();
  await expect(input(page)).not.toBeFocused();
  await page.reload();
  await drawn();
  await expect(input(page)).not.toBeFocused();
  await page.getByRole("banner").getByRole("link", { name: "Tasks", exact: true }).click();
  await expect(page).toHaveURL(/\/tasks$/);
  await page.goBack();
  await drawn();
  await expect(input(page)).not.toBeFocused();
});

/** An agent's page with two shells in its dock, their ids in the order of their tabs. */
async function docked(page: Page) {
  await page.addInitScript(
    `localStorage.getItem("bazhen.shells-dock") ?? localStorage.setItem("bazhen.shells-dock", '{"hidden":false}')`,
  );
  const { agentId } = await launchProbe(page);
  const shells = [
    await openShell(page, { linkedAgentId: agentId }),
    await openShell(page, { linkedAgentId: agentId }),
  ];
  await page.goto(appPage(`/agents/${agentId}`));
  const tabs = dock(page).getByRole("tab");
  await expect(tabs).toHaveCount(2);
  const ids = await tabs.evaluateAll((all) => all.map((tab) => tab.getAttribute("data-key") ?? ""));
  expect(new Set(ids)).toEqual(new Set(shells));
  const [first = "", second = ""] = ids;
  return { agentId, tabs, first, second };
}

test("beside its shells, an agent opened takes focus, and a shell's tab, key and dock that shell", async ({
  page,
}) => {
  const { agentId, tabs, first, second } = await docked(page);
  await agentLine(page, agentId).click();
  await expect(typing(own(page))).toBeFocused();

  await tabs.nth(1).click();
  await expect(inputOf(page, second)).toBeFocused();
  // The tab already selected, too.
  await typing(own(page)).focus();
  await tabs.nth(1).click();
  await expect(inputOf(page, second)).toBeFocused();

  // Arrows only move along the tabs, until Enter.
  await tabs.nth(1).focus();
  await page.keyboard.press("ArrowLeft");
  await expect(inputOf(page, first)).toBeAttached();
  await expect(tabs.nth(0)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(inputOf(page, first)).toBeFocused();

  // From the agent's own terminal.
  await typing(own(page)).focus();
  await page.keyboard.press("Control+Shift+BracketRight");
  await expect(inputOf(page, second)).toBeFocused();

  await page.keyboard.press("Control+Shift+KeyJ");
  await expect(dock(page)).toHaveCount(0);
  await expect(typing(own(page))).toBeFocused();
  await page.keyboard.press("Control+Shift+KeyJ");
  await expect(inputOf(page, second)).toBeFocused();
  await dock(page).getByRole("button", { name: "Hide" }).click();
  await expect(typing(own(page))).toBeFocused();
});

test("a new shell takes focus, and closing one gives it to the next, then to the agent", async ({
  page,
}) => {
  const { tabs, first } = await docked(page);
  await dock(page).getByRole("button", { name: "+ Shell here" }).click();
  await expect(tabs).toHaveCount(3);
  const made = await dock(page).getByRole("tab", { selected: true }).getAttribute("data-key");
  closeLater(made ?? "");
  await expect(inputOf(page, made ?? "")).toBeFocused();

  // By Delete, focus stays on the tabs, for the next Delete to reach no program.
  await dock(page).getByRole("tab", { selected: true }).focus();
  await page.keyboard.press("Delete");
  await expect(tabs).toHaveCount(2);
  // It may be on another tab than the shown shell's: the next Delete then only goes to that one.
  await page.keyboard.press("Delete");
  await expect(dock(page).getByRole("tab", { selected: true })).toBeFocused();

  await tabs.nth(0).click();
  await expect(inputOf(page, first)).toBeFocused();
  await tabs.nth(0).locator(".tab-close").click();
  await expect(tabs).toHaveCount(1);
  await expect(typing(dock(page))).toBeFocused();
  await tabs.nth(0).locator(".tab-close").click();
  await expect(tabs).toHaveCount(0);
  await expect(typing(own(page))).toBeFocused();
});

test("Go to shows an agent's shell in its hidden dock and focuses it, not the agent", async ({
  page,
}) => {
  const { tabs, second } = await docked(page);
  await tabs.nth(0).click();
  await dock(page).getByRole("button", { name: "Hide" }).click();
  await expect(dock(page)).toHaveCount(0);
  await page.getByRole("banner").getByRole("link", { name: "Tasks", exact: true }).click();
  await page.getByRole("banner").getByRole("button", { name: "Go to" }).click();
  const goTo = page.getByRole("dialog", { name: "Go to" });
  await goTo.getByRole("textbox", { name: "Go to" }).pressSequentially("$");
  const row = goTo.locator(`[data-key="shell:${second}"]`);
  await expect(row).toBeVisible();
  while ((await row.getAttribute("data-focused")) === null) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(goTo).toHaveCount(0);
  await expect(inputOf(page, second)).toBeFocused();
});

test("a tap opens an agent with no soft keyboard, on a phone and on a laptop's touch screen", async ({
  browser,
  page,
}: {
  browser: Browser;
  page: Page;
}) => {
  const { agentId } = await launchProbe(page);
  for (const isMobile of [true, false]) {
    const context = await browser.newContext({
      hasTouch: true,
      isMobile,
      viewport: { width: 1280, height: 800 },
    });
    const touch = await context.newPage();
    await touch.goto(appPage("/tasks"));
    await agentLine(touch, agentId).tap();
    await expect(touch).toHaveURL(new RegExp(`/agents/${agentId}$`));
    await expect(input(touch)).toBeAttached();
    await expect(input(touch)).not.toBeFocused();
    await context.close();
  }
});
