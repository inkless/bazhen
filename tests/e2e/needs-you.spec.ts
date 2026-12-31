import type { Page } from "@playwright/test";
import {
  answerOnSocket,
  badged,
  clickNotification,
  dropRaised,
  escalate,
  failTurn,
  notificationsAsMade,
  notificationsMade,
  openNeeds,
  raiseApproval,
  raiseQuestion,
  raiseQuestions,
  routeViews,
  showPage,
  standInForNotifications,
} from "./needs.ts";
import { appPage, daemonHome, expect, launch, test, uniqueName } from "./page.ts";

/** A word a summary carries that nothing outside the page may: a command can hold a secret. */
const MARKER = "sk-e2e-private";

// Each held approval is let go before its agent closes, so none stays open into the next test.
test.afterEach(() => dropRaised());

/** How long a card just come to takes no key that answers, in ms, whatever else is pressed. */
const SETTLED = 500;

test("lists what needs the person in the daemon's order, each with only its actions, and answers the agent as pressed", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const allowed = await raiseApproval(home, agentId, "ship release-one");
  const denied = await raiseApproval(home, agentId, "ship release-two");
  await raiseQuestion(home, agentId, "Which database?");
  const order = (await openNeeds(home)).map(({ id }) => id);

  await page.goto(appPage("/needs-you"));
  const open = page.getByRole("list", { name: "Open" });
  await expect
    .poll(() =>
      open.getByRole("listitem").evaluateAll((rows) => rows.map((row) => row.dataset.need)),
    )
    .toEqual(order);
  const row = (text: string) => open.getByRole("listitem").filter({ hasText: text });
  // It says whose to a screen reader.
  const terminal: unknown = expect.stringMatching(/^Open terminal, agent /);
  expect([
    await row("release-one").locator(".button-label").allTextContents(),
    await row("release-two").locator(".button-label").allTextContents(),
    await row("Which database?").locator(".button-label").allTextContents(),
  ]).toEqual([
    ["Allow", "Deny", "Deny with a reason", terminal],
    ["Allow", "Deny", "Deny with a reason", terminal],
    [terminal],
  ]);
  await expect(row("Which database?")).toContainText("Answer it in the agent's terminal.");

  await row("release-one").getByRole("button", { name: "Allow" }).click();
  await expect(row("release-one")).toHaveCount(0);
  // A card that has just moved up takes no click for half a second.
  await page.waitForTimeout(500);
  await row("release-two").getByRole("button", { name: "Deny", exact: true }).click();
  expect([await allowed.decision, await denied.decision]).toEqual(["allow", "deny"]);
  await expect(row("ship release-")).toHaveCount(0);
  await page.getByRole("button", { name: /^Show closed/ }).click();
  const closed = page.getByRole("list", { name: "Closed" });
  await expect(closed.getByRole("listitem").filter({ hasText: "ship release-" })).toHaveCount(2);
});

test("reaches a row by J from the page's own focus, and its agent's terminal by Enter", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  await raiseQuestion(home, agentId, "Which colour?");

  await page.goto(appPage("/needs-you"));
  const rows = page.getByRole("list", { name: "Open" }).getByRole("listitem");
  const asked = rows.filter({ hasText: "Which colour?" });
  await expect(asked).toBeVisible();
  // Its bare ground clicked, the list has focus with no card marked.
  const list = page.getByRole("region", { name: "Open and closed needs" });
  await list.click({ position: { x: 4, y: 4 } });
  await expect(list).toBeFocused();
  // J goes on from there to the first card, and then through what each offers.
  await page.keyboard.press("j");
  await expect(rows.first().locator(":focus")).toHaveCount(1);
  while ((await asked.locator(":focus").count()) === 0) await page.keyboard.press("j");
  await expect(asked.getByRole("button", { name: /^Open terminal/ })).toBeFocused();
  await page.waitForTimeout(SETTLED);
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(appPage(`/agents/${agentId}`));
});

test("puts the cursor on the first card however the person comes to the page, from a terminal typed in or only clicked", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  await raiseApproval(home, agentId, "ship release-one");
  const line = page.getByRole("navigation", { name: "Rail" }).locator(`[data-agent="${agentId}"]`);
  const terminal = page.locator(".docked-room-main .terminal-host");
  const bar = page.getByRole("banner");
  const list = page.getByRole("list", { name: "Open" });
  const first = list.getByRole("listitem").first();
  const seen = first.locator(":focus-visible");
  const from = {
    "only clicked": () => terminal.click(),
    "typed in": () => page.keyboard.type("x"),
  };
  const ways = {
    "its key": () => page.keyboard.press("Control+Shift+KeyI"),
    "a click on it": () => bar.getByRole("link", { name: /^Needs you/ }).click(),
    "Go to": async () => {
      await bar.getByRole("button", { name: "Go to" }).click();
      const goTo = page.getByRole("dialog", { name: "Go to" });
      await goTo.getByRole("textbox", { name: "Go to" }).fill("needs you");
      await goTo.getByRole("menuitem", { name: /^Needs you/ }).click();
    },
    back: () => page.goBack(),
  };
  const marked: Record<string, number> = {};
  for (const [at, use] of Object.entries(from)) {
    for (const [way, go] of Object.entries(ways)) {
      // By a load of the page, on which nothing was pressed yet.
      await page.goto(appPage("/needs-you"));
      await expect(seen).toHaveCount(1);
      await line.getByRole("button").first().click();
      await expect(terminal.getByRole("textbox")).toBeFocused();
      await use();
      await go();
      await expect(first).toBeVisible();
      await page.waitForTimeout(SETTLED);
      marked[`${at}, by ${way}`] = await seen.count();
    }
  }
  const all = Object.keys(from).flatMap((at) => Object.keys(ways).map((way) => `${at}, by ${way}`));
  expect(marked).toEqual(Object.fromEntries(all.map((one) => [one, 1])));
  // And the keys work at once.
  const on = await first.locator(":focus").textContent();
  await page.keyboard.press("ArrowDown");
  await expect(first.locator(":focus")).not.toHaveText(on ?? "");
});

test("puts the cursor back on a card by F6 to the list, and as the window grows narrow under it", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  await raiseApproval(home, agentId, "ship release-one");
  await page.goto(appPage("/needs-you"));
  const seen = page
    .getByRole("list", { name: "Open" })
    .getByRole("listitem")
    .first()
    .locator(":focus-visible");
  await expect(seen).toHaveCount(1);
  await page.keyboard.press("F6");
  await expect(seen).toHaveCount(0);
  await page.keyboard.press("Shift+F6");
  await expect(seen).toHaveCount(1);
  await page.setViewportSize({ width: 390, height: 800 });
  await expect(page.getByRole("tab", { name: /^Needs you/ })).toBeVisible();
  await page.waitForTimeout(SETTLED);
  await expect(seen).toHaveCount(1);
});

test("brings the cursor to the first card by its key from a card or an answer only clicked, and leaves the pick, and words with the caret in them", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  await raiseApproval(home, agentId, "ship release-one");
  const { id } = await escalate(home, agentId, "Ship it on Monday?", ["Yes", "Not yet"]);
  await page.goto(appPage("/needs-you"));
  const list = page.getByRole("list", { name: "Open" });
  const first = list.getByRole("listitem").first();
  const card = page.locator(`[data-need="${id}"]`);
  const answer = card.getByRole("radio", { name: "Not yet" });
  const clicked = {
    "the first card's text": first.getByText("ship release-one"),
    "another card's text": card.getByText("Ship it on Monday?"),
    "an answer": card.getByText("Not yet"),
  };
  const marked: Record<string, number[]> = {};
  for (const [what, place] of Object.entries(clicked)) {
    await place.click();
    const before = await list.locator(":focus-visible").count();
    await page.keyboard.press("Control+Shift+KeyI");
    marked[what] = [before, await first.locator(":focus-visible").count()];
  }
  expect(marked).toEqual(Object.fromEntries(Object.keys(clicked).map((what) => [what, [0, 1]])));
  await expect(answer).toBeChecked();
  await card.getByRole("textbox").click();
  await page.keyboard.type("later");
  await page.keyboard.press("Control+Shift+KeyI");
  await page.keyboard.type(" on");
  await expect(card.getByRole("textbox")).toHaveValue("later on");
  await expect(answer).toBeChecked();
  // Sent, as one left open would stand in the next test's list.
  await card.getByRole("button", { name: "Send" }).click();
  await expect(card).toHaveCount(0);
});

test("puts the cursor on the first card by its key where the list comes only after the page", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  await raiseApproval(home, agentId, "ship release-one");
  const views = await routeViews(page);
  views.hold();
  await page.goto(appPage("/settings"));
  await page.getByRole("heading", { name: "Settings" }).first().click();
  await page.keyboard.press("Control+Shift+KeyI");
  await expect(page.getByRole("heading", { name: "Needs you" })).toBeVisible();
  const first = page.getByRole("list", { name: "Open" }).getByRole("listitem").first();
  const early = await first.count();
  views.release();
  await expect(first.locator(":focus-visible")).toHaveCount(1);
  expect(early).toBe(0);
});

test("fits a phone's width, every button of a row whole", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("n".repeat(31)));
  await raiseApproval(home, agentId, "ship release-one");
  await failTurn(home, await launch(page, uniqueName("f".repeat(31))), "overloaded");
  await page.goto(appPage("/needs-you"));
  const open = page.getByRole("list", { name: "Open" });
  await expect(open.getByRole("listitem")).toHaveCount(2);
  const buttons = open.getByRole("button");
  await expect(buttons.first()).toBeVisible();
  const cut = await buttons.evaluateAll((all) =>
    all
      .map((button) => button.getBoundingClientRect())
      .filter(({ left, right }) => left < 0 || Math.round(right) > 390),
  );
  expect(cut).toEqual([]);
});

test("answers approvals by A and D, going on to the next as each closes", async ({ page }) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const raised = [
    await raiseApproval(home, agentId, "ship by-key-one"),
    await raiseApproval(home, agentId, "ship by-key-two"),
  ];
  const order = (await openNeeds(home)).map(({ id }) => id);
  const [first, second] = raised.toSorted((a, b) => order.indexOf(a.id) - order.indexOf(b.id));

  await page.goto(appPage("/needs-you"));
  const row = (id: string | undefined) => page.locator(`[data-need="${id}"]`);
  await row(first?.id).focus();
  await page.waitForTimeout(SETTLED);
  await page.keyboard.press("a");
  expect(await first?.decision).toBe("allow");
  await expect(row(first?.id)).toHaveCount(0);
  await expect(row(second?.id).getByRole("button", { name: "Allow" })).toBeFocused();
  await page.waitForTimeout(SETTLED);
  await page.keyboard.press("d");
  expect(await second?.decision).toBe("deny");
  await expect(row(second?.id)).toHaveCount(0);
});

test("denies with a reason from a phone, which the agent is given, and lets the card go", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const raised = await raiseApproval(home, agentId, "ship with-why");
  await page.goto(appPage("/needs-you"));
  const card = page.locator(`[data-need="${raised.id}"]`);
  await card.getByRole("button", { name: "Deny with a reason" }).click();
  const box = card.getByRole("textbox", { name: "Your reason" });
  await expect(box).toBeFocused();
  await box.fill("Not on main.\nUse a branch.");
  await card.getByRole("button", { name: "Deny, with your words" }).click();
  expect([await raised.decision, await raised.message]).toEqual([
    "deny",
    "Not on main.\nUse a branch.",
  ]);
  await expect(card).toHaveCount(0);
});

test("picks an answer by its number, keeps it over a visit elsewhere, and sends it with words as one", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const { id } = await escalate(home, agentId, "Ship it on Monday?", [
    "Yes: it is ready (recommended)",
    "Not yet: I ask again",
  ]);
  await page.goto(appPage("/needs-you"));
  const card = page.locator(`[data-need="${id}"]`);
  const send = card.getByRole("button", { name: "Send" });
  const answer = (name: RegExp) => card.getByRole("radio", { name });
  await expect(answer(/^Yes.*Recommended.*it is ready$/)).not.toBeChecked();
  await expect(send).toBeDisabled();
  await card.focus();
  await page.keyboard.press("2");
  await expect(answer(/^Not yet/)).toBeFocused();
  await page.keyboard.press("1");
  await page.keyboard.press("1");
  await expect(answer(/^Yes/)).toBeChecked();
  await page.keyboard.press("Space");
  await expect(answer(/^Yes/)).not.toBeChecked();
  await answer(/^Yes/).click();
  await answer(/^Yes/).click();
  await expect(send).toBeDisabled();
  await card.focus();
  await page.keyboard.press("2");

  await card.getByRole("button", { name: /^Open terminal/ }).click();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}`));
  await page.goBack();
  await expect(answer(/^Not yet/)).toBeChecked();
  await card.getByRole("textbox").fill("Ask me on Tuesday.");
  const posted = page.waitForRequest((request) => request.url().includes(`${id}/reply`));
  await send.click();
  expect((await posted).postDataJSON()).toMatchObject({ body: "Not yet\n\nAsk me on Tuesday." });
  await expect(card).toHaveCount(0);
});

/** An answer that Claude Code offers. */
const option = (label: string) => ({ label, description: `about ${label}` });

test("answers what Claude Code asks at once by numbers and words, each question by its own", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const { id, answers } = await raiseQuestions(home, agentId, [
    { question: "Tabs?", multiSelect: false, options: [option("Yes (Recommended)"), option("No")] },
    { question: "Where?", multiSelect: true, options: [option("Code"), option("Docs")] },
  ]);
  await page.goto(appPage("/needs-you"));
  const card = page.locator(`[data-need="${id}"]`);
  const send = card.getByRole("button", { name: "Send" });
  await card.focus();
  await page.keyboard.press("1");
  await expect(card.getByRole("status")).toHaveText("1 of 2 has no answer yet");
  await expect(send).toBeDisabled();
  await page.waitForTimeout(SETTLED);
  await page.keyboard.press("Enter");
  await page.keyboard.press("2");
  await page.keyboard.press("1");
  await card.getByRole("group", { name: "Where?" }).getByRole("textbox").fill("not the old ones");
  await expect(card.getByText("no answer yet")).toHaveCount(0);
  await send.click();
  expect(await answers).toEqual({
    "Tabs?": "Yes (Recommended)",
    "Where?": "Code, Docs\n\nnot the old ones",
  });
  await expect(card).toHaveCount(0);
});

test("answers no card that has just moved under the pointer by the second click of a double click", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const raised = [
    await raiseApproval(home, agentId, "ship twice-one"),
    await raiseApproval(home, agentId, "ship twice-two"),
  ];
  const order = (await openNeeds(home)).map(({ id }) => id);
  const [first, second] = raised.toSorted((a, b) => order.indexOf(a.id) - order.indexOf(b.id));

  await page.goto(appPage("/needs-you"));
  const card = (id: string | undefined) => page.locator(`[data-need="${id}"]`);
  const allow = (id: string | undefined) => card(id).getByRole("button", { name: "Allow" });
  await expect(allow(second?.id)).toBeVisible();
  const at = await allow(first?.id).boundingBox();
  if (at === null) throw new Error("no Allow to click");
  const [x, y] = [at.x + at.width / 2, at.y + at.height / 2];
  await page.mouse.click(x, y);
  // Polled each frame: an expect's retries could see the card gone only after the wait is over.
  await page.waitForFunction(`!document.querySelector('[data-need="${first?.id}"]')`, undefined, {
    polling: "raf",
  });
  expect(await allow(second?.id).boundingBox()).toEqual(at);
  await page.mouse.click(x, y);
  // Once it has been in place a while the card answers, and by what is pressed then.
  await page.waitForTimeout(500);
  await card(second?.id).getByRole("button", { name: "Deny", exact: true }).click();
  expect([await first?.decision, await second?.decision]).toEqual(["allow", "deny"]);
});

test("shows a paired browser the command an approval asks to run, as its owner is shown it", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const approval = await raiseApproval(home, agentId, "ship detail");
  expect(approval.command).toBe("ship detail");

  await page.goto(appPage("/needs-you"));
  const row = page
    .getByRole("list", { name: "Open" })
    .getByRole("listitem")
    .filter({ hasText: "ship detail" });
  await expect(row.getByRole("button", { name: "Allow" })).toBeVisible();
  await expect(row.getByRole("heading")).toHaveText("ship detail");
  await expect(row.locator("code"), "and says it once").toHaveCount(0);
});

test("counts what's open on the page's title, and clears it once nothing is", async ({ page }) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  await page.goto(appPage("/needs-you"));
  const before = (await openNeeds(home)).length;
  await expect(page).toHaveTitle(badged(before));

  const first = await raiseApproval(home, agentId, "ship badge-one");
  const second = await raiseApproval(home, agentId, "ship badge-two");
  await expect(page).toHaveTitle(badged(before + 2));
  await answerOnSocket(home, first.id, "allow");
  await expect(page).toHaveTitle(badged(before + 1));
  await answerOnSocket(home, second.id, "deny");
  await expect(page).toHaveTitle(badged(before));
});

/**
 * The title the browser shows for `page`: each entry of its history keeps one, which a step to it
 * brings back, whatever the document's own is by then.
 */
async function shownTitle(page: Page): Promise<string | undefined> {
  const cdp = await page.context().newCDPSession(page);
  const { currentIndex, entries } = await cdp.send("Page.getNavigationHistory");
  await cdp.detach();
  return entries[currentIndex]?.title;
}

test("counts what's open now after steps back and forward, not what was when each page was left", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const before = (await openNeeds(home)).length;
  const first = await raiseApproval(home, agentId, "ship step-one");
  await page.goto(appPage("/settings"));
  await expect(page).toHaveTitle(badged(before + 1));
  const bar = page.getByRole("banner");
  await bar.getByRole("link", { name: /^Needs you/ }).click();
  await bar.getByRole("link", { name: "Tasks", exact: true }).click();
  await expect(page).toHaveURL(/\/tasks$/);

  await answerOnSocket(home, first.id, "allow");
  await expect(page).toHaveTitle(badged(before));
  await page.evaluate("history.back()");
  await page.evaluate("history.back()");
  await expect(page).toHaveURL(/\/settings$/);
  await expect.poll(() => shownTitle(page)).toBe(badged(before));

  await raiseApproval(home, agentId, "ship step-two");
  await expect(page).toHaveTitle(badged(before + 1));
  await page.evaluate("history.forward()");
  await page.evaluate("history.forward()");
  await expect(page).toHaveURL(/\/tasks$/);
  await expect.poll(() => shownTitle(page)).toBe(badged(before + 1));
});

test("says the daemon's refusal of an answer in a toast, and gives the row its actions back", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const line = await routeViews(page);
  // Raised first: a card that arrives on a loaded page takes no click for half a second.
  const approval = await raiseApproval(home, agentId, "ship deploy");
  await page.goto(appPage("/needs-you"));
  const row = page
    .getByRole("list", { name: "Open" })
    .getByRole("listitem")
    .filter({ hasText: "ship deploy" });
  await expect(row.getByRole("button", { name: "Allow" })).toBeEnabled();

  // Answered on this machine while the page still shows it open: its own answer comes too late.
  line.hold();
  await answerOnSocket(home, approval.id, "allow");
  expect(await approval.decision).toBe("allow");
  await row.getByRole("button", { name: "Allow" }).click();
  // In the toasts' region, which React Aria names by how many it holds, not on the row.
  const refusal = page.getByRole("region", { name: /^\d+ notifications?\.$/ }).getByRole("alert");
  await expect(refusal).toContainText("Allow didn't go through for");
  await expect(refusal).toContainText(`attention item ${approval.id} is not open`);
  await expect(row.getByRole("button", { name: "Allow" })).toBeEnabled();

  line.release();
  await expect(row).toHaveCount(0);
});

test("undoes a dismissal from the closed rows, and puts the row back among the open", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const failed = await failTurn(home, agentId, uniqueName("failed"));

  await page.goto(appPage("/needs-you"));
  const open = page.getByRole("list", { name: "Open" }).locator(`[data-need="${failed.id}"]`);
  await open.getByRole("button", { name: "Dismiss" }).click();
  await expect(open).toHaveCount(0);
  await page.getByRole("button", { name: /^Show closed/ }).click();
  const closed = page.getByRole("list", { name: "Closed" }).locator(`[data-closed="${failed.id}"]`);
  await expect(closed).toContainText("dismissed");
  await closed.getByRole("button", { name: /^Undo/ }).click();

  await expect(closed).toHaveCount(0);
  await expect(open.getByRole("button", { name: "Dismiss" })).toBeVisible();
  expect((await openNeeds(home)).map(({ id }) => id)).toContain(failed.id);
});

/** Opens the app at `/settings`, where no row shows, with notifications stood in for. */
async function openElsewhere(page: Page) {
  await standInForNotifications(page);
  const line = await routeViews(page);
  await page.goto(appPage("/settings"));
  await line.bodied;
  return line;
}

test("notifies of an item that opens only while the page is hidden, titled by agent and kind", async ({
  page,
}) => {
  const home = daemonHome();
  const name = uniqueName("needs");
  const agentId = await launch(page, name);
  await openElsewhere(page);
  const before = (await openNeeds(home)).length;

  await raiseApproval(home, agentId, "ship shown");
  await expect(page).toHaveTitle(badged(before + 1));
  expect(await notificationsMade(page)).toEqual([]);

  await showPage(page, false);
  await raiseApproval(home, agentId, "ship hidden");
  await expect
    .poll(() => notificationsMade(page))
    .toEqual([{ title: `@${name}`, body: "Approval: needs you" }]);
});

test("tells nothing of an item's summary outside the page: not in a notification, nor the title", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  await openElsewhere(page);
  await showPage(page, false);

  await raiseApproval(home, agentId, `ship secret ${MARKER}`);
  await expect.poll(async () => (await notificationsMade(page)).length).toBe(1);
  await raiseQuestions(home, agentId, [
    {
      question: `Which key, ${MARKER}?`,
      multiSelect: false,
      options: [{ label: MARKER, description: MARKER }],
    },
  ]);
  await expect.poll(async () => (await notificationsMade(page)).length).toBe(2);
  expect(await notificationsAsMade(page)).not.toContain(MARKER);
  expect(await page.title()).not.toContain(MARKER);
});

test("tells four items that opened over a sleep as one notification, which opens Needs you", async ({
  page,
}) => {
  // A launch may take 20 s, and the page's reconnect after the sleep as long again.
  test.slow();
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const line = await openElsewhere(page);
  await showPage(page, false);

  // Four open while the page can't hear of them, and reach it in one body when it reconnects.
  await line.cut();
  await Promise.all([1, 2, 3, 4].map((n) => raiseApproval(home, agentId, `ship batch-${n}`)));
  line.restore();
  await expect
    .poll(() => notificationsMade(page), { timeout: 30_000 })
    .toEqual([{ title: "Needs you", body: "4 need you" }]);

  await clickNotification(page, 0);
  await expect(page).toHaveURL(/\/needs-you$/);
  await expect(page.getByRole("heading", { name: "Needs you" })).toBeVisible();
});

test.describe("with a finger alone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test("opens with no answer marked and no key on a button, so that the first tap moves nothing", async ({
    page,
  }) => {
    const home = daemonHome();
    await raiseApproval(home, await launch(page, uniqueName("needs")), "ship release-one");
    // A new page, on which nothing was pressed yet, from the app's own address.
    const opened = await page.context().newPage();
    await opened.goto(appPage("/"));
    const row = opened.getByRole("list", { name: "Open" }).getByRole("listitem").first();
    await expect(row).toContainText("ship release-one");
    const looks = async () => ({
      cursors: await row.locator(":focus-visible").count(),
      keys: await row.locator(".button-kbd:visible").count(),
      height: (await row.boundingBox())?.height,
    });
    const before = await looks();
    await row.getByText("ship release-one").first().tap();
    expect([before.cursors, before.keys, await looks()]).toEqual([0, 0, before]);
    await opened.close();
  });
});

/** A wide window, where the centre sits beside the rail, and a phone's, where it is a tab. */
const SIZES = [
  { width: 1280, height: 700 },
  { width: 390, height: 700 },
] as const;

for (const size of SIZES) {
  test(`scrolls its list by Page Down and the wheel under its head and the banner over what the daemon last said, which stay put, ${String(size.width)} wide`, async ({
    page,
  }) => {
    test.slow();
    const home = daemonHome();
    const agentId = await launch(page, uniqueName("needs"));
    const asked = Array.from({ length: 8 }, (_, n) => `Which shard, ${String(n + 1)}?`);
    await Promise.all(asked.map((question) => raiseQuestion(home, agentId, question)));
    await page.setViewportSize(size);
    const line = await routeViews(page);
    await page.goto(appPage("/needs-you"));
    const rows = page.getByRole("list", { name: "Open" }).getByRole("listitem");
    await expect(rows).toHaveCount(asked.length);

    await line.cut();
    const centre = page.getByRole("main");
    const banner = centre.getByRole("status").filter({ hasText: /Bazhen/ });
    await expect(banner).toHaveText("Can't reach Bazhen. Showing what it last said.");
    const head = page.getByRole("heading", { name: "Needs you", level: 1 });
    const pane = centre.getByRole("region", { name: "Open and closed needs" });
    const tops = async () => ({
      centre: (await centre.boundingBox())?.y,
      banner: (await banner.boundingBox())?.y,
      head: (await head.boundingBox())?.y,
    });
    const before = await tops();
    // The list is long enough to scroll at all: its last row starts out of view.
    await expect(rows.last()).not.toBeInViewport();

    // Alt+F6, to the centre from anywhere, lands on the first card, and Page Down scrolls its list with no Tab.
    await page.keyboard.press("Alt+F6");
    await expect(rows.first().locator(":focus")).toHaveCount(1);
    await page.keyboard.press("PageDown");
    await expect.poll(() => pane.evaluate((list) => list.scrollTop)).toBeGreaterThan(0);

    await rows.first().hover();
    await page.mouse.wheel(0, 5000);
    await expect(rows.last()).toBeInViewport();
    expect([await tops(), await centre.evaluate((main) => main.scrollTop)]).toEqual([before, 0]);
    expect(before.banner).toBe(before.centre);
  });
}
