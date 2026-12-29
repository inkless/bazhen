import type { Browser, Locator, Page } from "@playwright/test";
import { launchProbe } from "./probe.ts";
import { workDir } from "./env.ts";
import { appPage, expect, newContext, screen, SHELL_STEPS, test, withConfig } from "./page.ts";
import { closeLater, closeOpenedShells, input, openShell, probe, PROMPT } from "./shell-page.ts";
import { routeStreams } from "./streams.ts";

// Opening an agent or a shell puts focus in its terminal, and the key that opened it never reaches
// the program: an agent may be asking a question that Enter answers.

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

/** Waits until the probe's terminal is attached, as a key pressed before that is dropped. */
async function attached(page: Page) {
  const host = own(page).locator(".terminal-host");
  await expect
    .poll(async () => screen(page, (await host.getAttribute("data-terminal-id")) ?? ""))
    .toContain("key-probe ready");
}

/** Keeps each ask to open a shell from the daemon until the answered function is called. */
async function holdOpens(page: Page) {
  const { promise: held, resolve: answer } = Promise.withResolvers<void>();
  await page.route("**/v1/shells", async (route) => {
    await held;
    await route.continue();
  });
  return answer;
}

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

test("a new shell of the rail's takes focus though Shift was pressed since, and none from someone who clicked elsewhere", async ({
  page,
}) => {
  await page.goto(appPage("/tasks"));
  const made = rail(page).getByRole("button", { name: "New shell" });
  /** Presses New shell, does `act` before it is open, and gives the shell's input. */
  const openAfter = async (act: () => Promise<void>) => {
    const answer = await holdOpens(page);
    const from = page.url();
    await made.click();
    await act();
    answer();
    await expect(page).not.toHaveURL(from);
    await expect(page).toHaveURL(/\/shells\/term_[0-9a-f]+$/);
    await page.unroute("**/v1/shells");
    const id = page.url().split("/").at(-1) ?? "";
    closeLater(id);
    await expect(inputOf(page, id)).toBeAttached();
    return inputOf(page, id);
  };
  await expect(await openAfter(() => page.keyboard.press("Shift"))).toBeFocused();
  await page.getByRole("banner").getByRole("link", { name: "Tasks", exact: true }).click();
  await expect(page).toHaveURL(/\/tasks$/);
  const other = await openAfter(() => page.getByRole("main").click({ position: { x: 4, y: 4 } }));
  await expect(other).not.toBeFocused();
});

/** The shell a key opened from the page at `from`, once it is typed in and at its prompt. */
async function madeFrom(page: Page, from: string) {
  await expect(page).not.toHaveURL(from);
  await expect(page).toHaveURL(/\/shells\/term_[0-9a-f]+$/);
  const id = page.url().split("/").at(-1) ?? "";
  closeLater(id);
  await expect(inputOf(page, id)).toBeFocused();
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toMatch(PROMPT);
  return id;
}

test("a key opens a standalone shell to type in from any page, and others step between them", async ({
  page,
}) => {
  await withConfig(SHELL_STEPS, async () => {
    const program = await launchProbe(page);
    await typing(own(page)).focus();
    const before = program.mark();
    // Focus is reported as it moves.
    const received = () => program.received(before).replaceAll(/1b5b(?:49|4f)/g, "");
    // The keys nearest to it are the program's still.
    for (const key of ["Control+r", "Control+t", "Alt+t"]) await page.keyboard.press(key);
    const sent = Buffer.from("\x12\x14\x1bt").toString("hex");
    await expect.poll(received).toBe(sent);
    let from = page.url();
    await page.keyboard.press("Control+Shift+Alt+KeyT");
    const first = await madeFrom(page, from);
    await page.keyboard.type("echo $((40 + 2))");
    await page.keyboard.press("Enter");
    await expect.poll(() => screen(page, first)).toMatch(/^42\s*$/m);
    expect(received()).toBe(sent);

    await page.getByRole("banner").getByRole("link", { name: "Tasks", exact: true }).click();
    await expect(page).toHaveURL(/\/tasks$/);
    from = page.url();
    await page.keyboard.press("Control+Shift+Backslash");
    const second = await madeFrom(page, from);

    await page.keyboard.press("Control+Alt+Shift+ArrowRight");
    await expect(page).not.toHaveURL(new RegExp(second));
    await expect(input(page)).toBeFocused();
    await page.keyboard.press("Control+Alt+Shift+ArrowLeft");
    await expect(page).toHaveURL(new RegExp(`/shells/${second}$`));
    await expect(inputOf(page, second)).toBeFocused();
  });
});

test("what is typed in a shell before it is attached reaches it, in order, once it is", async ({
  page,
}) => {
  const id = await openShell(page, { cwd: workDir() });
  const streams = await routeStreams(page);
  await page.goto(appPage("/tasks"));
  const release = streams.holdNew();
  await rail(page).locator(`a[href="/shells/${id}"]`).click();
  await expect(inputOf(page, id)).toBeFocused();
  await expect.poll(() => streams.heldOnNewest()).toContain("attached");
  await page.keyboard.type("echo one-");
  release();
  await page.keyboard.type("two");
  await page.keyboard.press("Enter");
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toMatch(/^one-two\s*$/m);
});

for (const [where, chord] of [
  ["a standalone shell", "Control+Shift+Alt+KeyT"],
  ["a shell beside the agent", "Control+Shift+Backslash"],
] as const) {
  test(`what is typed right after the key for ${where} is its own, and none of it the agent's`, async ({
    page,
  }) => {
    const program = await launchProbe(page);
    await typing(own(page)).focus();
    const before = program.mark();
    const answer = await holdOpens(page);
    const asked = page.waitForRequest("**/v1/shells");
    await page.keyboard.press(chord);
    await asked;
    // Pressed again before it is open, it asks for no second one.
    await page.keyboard.press(chord);
    await page.keyboard.type("echo $((40 + 1))");
    await page.keyboard.press("Enter");
    await page.keyboard.type("echo one-");
    const answered = page.waitForResponse("**/v1/shells");
    answer();
    const id = String(Reflect.get(Object(await (await answered).json()), "terminalId"));
    closeLater(id);
    await expect(inputOf(page, id)).toBeFocused();
    await page.keyboard.type("two");
    await page.keyboard.press("Enter");
    // What is typed as the first runs is echoed before what it prints.
    await expect
      .poll(() => screen(page, id), { timeout: 15_000 })
      .toMatch(/41\s*$[^]*^one-two\s*$/m);
    // Focus is reported as it moves.
    expect(program.received(before).replaceAll(/1b5b(?:49|4f)/g, "")).toBe("");
  });
}

test("nothing typed for a shell that didn't open reaches the agent, nor the next shell", async ({
  page,
}) => {
  const program = await launchProbe(page);
  await typing(own(page)).focus();
  const before = program.mark();
  const { promise: held, resolve: refuse } = Promise.withResolvers<void>();
  await page.route(
    "**/v1/shells",
    async (route) => {
      await held;
      await route.abort();
    },
    { times: 1 },
  );
  const asked = page.waitForRequest("**/v1/shells");
  await page.keyboard.press("Control+Shift+Alt+KeyT");
  await asked;
  await page.keyboard.type("echo lost");
  await page.keyboard.press("Enter");
  refuse();
  await expect(page.getByText("No new shell was opened.")).toBeVisible();

  const from = page.url();
  await page.keyboard.press("Control+Shift+Alt+KeyT");
  const id = await madeFrom(page, from);
  await page.keyboard.type("echo $((40 + 2))");
  await page.keyboard.press("Enter");
  await expect.poll(() => screen(page, id)).toMatch(/^42\s*$/m);
  expect(await screen(page, id)).not.toContain("lost");
  expect(program.received(before).replaceAll(/1b5b(?:49|4f)/g, "")).toBe("");
});

test("in the desktop window a standalone shell opens on its new tab's key and closes on W, back to the one before", async ({
  page,
}) => {
  await page.addInitScript({
    content: `Object.defineProperty(navigator, "userAgent", { get: () => "X11; Linux Electron/40" });`,
  });
  await page.goto(appPage("/tasks"));
  await expect(rail(page).getByRole("button", { name: "New shell" })).toBeVisible();
  let from = page.url();
  await page.keyboard.press("Control+Shift+KeyT");
  const first = await madeFrom(page, from);
  from = page.url();
  await page.keyboard.press("Control+Shift+KeyT");
  await madeFrom(page, from);
  await page.keyboard.press("Control+Shift+KeyW");
  await expect(page).toHaveURL(new RegExp(`/shells/${first}$`));
  await expect(inputOf(page, first)).toBeFocused();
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
    await attached(page);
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
  const answer = await holdOpens(page);
  // By its key, so that closing it puts focus back in the terminal.
  await page.keyboard.press("Control+Shift+KeyK");
  const goTo = page.getByRole("dialog", { name: "Go to" });
  await goTo.getByRole("textbox", { name: "Go to" }).pressSequentially("new shell, beside");
  await expect(goTo.locator('[data-key="action:shell.new"][data-focused]')).toBeVisible();
  // The shell isn't open yet, so the repeats come with focus back in the agent's terminal.
  await hold(page, "Enter", () => expect(typing(own(page))).toBeFocused());
  // Pressed anew, a key is the shell's.
  await page.keyboard.press("z");
  answer();
  const made = dock(page).getByRole("tab");
  await expect(made).toHaveCount(1, { timeout: 15_000 });
  const id = (await made.getAttribute("data-key")) ?? "";
  closeLater(id);
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toMatch(/z\s*$/m);
  // Focus is reported as it moves.
  expect(program.received(before).replaceAll(/1b5b(?:49|4f)/g, "")).toBe("");
});

test("an agent's line keeps focus while the arrows move along the list", async ({ page }) => {
  const { agentId } = await launchProbe(page);
  await launchProbe(page);
  await agentLine(page, agentId).focus();
  for (const key of ["ArrowDown", "ArrowUp"]) {
    await page.keyboard.press(key);
    await expect(rail(page).locator(":focus")).toHaveCount(1);
  }
});

test("a page load and a reload leave focus out of the terminal, and Back puts it there, by its key too", async ({
  page,
}) => {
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
  await expect(input(page)).toBeFocused();
  await page.keyboard.press("Control+Shift+BracketRight");
  await expect(page).toHaveURL(/\/tasks$/);
  await page.keyboard.press("Control+Shift+BracketLeft");
  await expect(input(page)).toBeFocused();
});

/** An agent's page with two shells in its dock, their ids in the order of their tabs. */
async function docked(page: Page) {
  await page.addInitScript(
    `localStorage.getItem("bazhen.panels") ?? localStorage.setItem("bazhen.panels", '{"shells":{"isOpen":true}}')`,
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
  await withConfig(SHELL_STEPS, async () => {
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
    await page.keyboard.press("Control+Alt+Shift+ArrowRight");
    await expect(inputOf(page, second)).toBeFocused();

    await page.keyboard.press("Control+Shift+KeyJ");
    await expect(dock(page)).toHaveCount(0);
    await expect(typing(own(page))).toBeFocused();
    await page.keyboard.press("Control+Shift+KeyJ");
    await expect(inputOf(page, second)).toBeFocused();
    await page.getByRole("button", { name: /^Shells \d+$/ }).click();
    await expect(typing(own(page))).toBeFocused();
  });
});

test("a new shell takes focus, and closing one gives it to the next, then to the agent", async ({
  page,
}) => {
  const { tabs, first, second } = await docked(page);
  await dock(page).getByRole("button", { name: "+ Shell here" }).click();
  await expect(tabs).toHaveCount(3);
  // Its tab can be there before it is the one selected.
  const ids = await tabs.evaluateAll((all) => all.map((tab) => tab.getAttribute("data-key") ?? ""));
  const made = ids.find((id) => id !== first && id !== second) ?? "";
  closeLater(made);
  await expect(inputOf(page, made)).toBeFocused();

  // By the keyboard, from the shell's tab.
  await dock(page).getByRole("tab", { selected: true }).focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await expect(tabs).toHaveCount(2);
  await expect(typing(dock(page))).toBeFocused();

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
  await page.getByRole("button", { name: /^Shells \d+$/ }).click();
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

test("a tap on an agent focuses its terminal, on a phone and on a laptop's touch screen", async ({
  browser,
  page,
}: {
  browser: Browser;
  page: Page;
}) => {
  const { agentId } = await launchProbe(page);
  for (const isMobile of [true, false]) {
    const context = await newContext(browser, {
      hasTouch: true,
      isMobile,
      viewport: { width: 1280, height: 800 },
    });
    const touch = await context.newPage();
    await touch.goto(appPage("/tasks"));
    await agentLine(touch, agentId).tap();
    await expect(touch).toHaveURL(new RegExp(`/agents/${agentId}$`));
    await expect(input(touch)).toBeFocused();
    await context.close();
  }
});

test("on an iPad with a keyboard, the key for the next agent focuses it", async ({
  browser,
  page,
}: {
  browser: Browser;
  page: Page;
}) => {
  const from = await launchProbe(page);
  const to = await launchProbe(page);
  const context = await newContext(browser, {
    hasTouch: true,
    userAgent:
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605.1.15",
    viewport: { width: 1280, height: 800 },
  });
  const iPad = await context.newPage();
  // Chromium says one touch point, and an iPad five.
  await iPad.addInitScript("Object.defineProperty(navigator, 'maxTouchPoints', { get: () => 5 })");
  await iPad.goto(appPage(`/agents/${from.agentId}`));
  await expect(typing(own(iPad))).toBeAttached();
  await expect(agentLine(iPad, to.agentId)).toBeVisible();
  const before = to.mark();
  await iPad.keyboard.press("Meta+ArrowDown");
  await expect(iPad).toHaveURL(new RegExp(`/agents/${to.agentId}$`));
  await expect(typing(own(iPad))).toBeFocused();
  await attached(iPad);
  await iPad.keyboard.press("z");
  await expect.poll(() => to.received(before)).toMatch(/7a$/);
  await context.close();
});

test("on a touch screen, closing a shell focuses the terminal it goes back to", async ({
  browser,
  page,
}: {
  browser: Browser;
  page: Page;
}) => {
  const back = await openShell(page, { cwd: workDir() });
  const closed = await openShell(page, { cwd: workDir() });
  const context = await newContext(browser, {
    hasTouch: true,
    viewport: { width: 1600, height: 900 },
  });
  const touch = await context.newPage();
  await touch.goto(appPage("/tasks"));
  for (const id of [back, closed]) {
    await rail(touch).locator(`a[href="/shells/${id}"]`).tap();
    await expect(touch).toHaveURL(new RegExp(`/shells/${id}$`));
    // Until its prompt draws, its profile may still run, which a close asks about.
    await expect.poll(() => screen(touch, id), { timeout: 15_000 }).toMatch(PROMPT);
  }
  const details = touch.getByRole("complementary", { name: "Details" });
  await details.getByRole("button", { name: "Close", exact: true }).tap();
  await expect(touch).toHaveURL(new RegExp(`/shells/${back}$`));
  await expect(inputOf(touch, back)).toBeFocused();
  await context.close();
});
