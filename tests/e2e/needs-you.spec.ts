import {
  answerOnSocket,
  badged,
  clickNotification,
  dropRaised,
  notificationsMade,
  openNeeds,
  raiseApproval,
  raiseQuestion,
  routeViews,
  showPage,
  standInForNotifications,
} from "./needs.ts";
import { appPage, daemonHome, expect, launch, test, uniqueName } from "./page.ts";

/** A word a summary carries that nothing outside the page may: a command can hold a secret. */
const MARKER = "sk-e2e-private";

// Each held approval is let go before its agent closes, so none stays open into the next test.
test.afterEach(() => dropRaised());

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
  expect([
    await row("release-one").getByRole("button").allTextContents(),
    await row("release-two").getByRole("button").allTextContents(),
    await row("Which database?").getByRole("button").allTextContents(),
  ]).toEqual([["Allow", "Deny"], ["Allow", "Deny"], []]);
  await expect(row("Which database?")).toContainText("Answer it in the agent's terminal.");

  await row("release-one").getByRole("button", { name: "Allow" }).click();
  await row("release-two").getByRole("button", { name: "Deny" }).click();
  expect([await allowed.decision, await denied.decision]).toEqual(["allow", "deny"]);
  await expect(row("ship release-")).toHaveCount(0);
  await page.getByRole("button", { name: /^Show closed/ }).click();
  const closed = page.getByRole("list", { name: "Closed" });
  await expect(closed.getByRole("listitem").filter({ hasText: "ship release-" })).toHaveCount(2);
});

test("sends a paired browser an approval without its detail, which only the owner is shown", async ({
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
  await expect(row.locator("code")).toHaveCount(0);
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

test("shows the daemon's refusal of an answer, and gives the row its actions back", async ({
  page,
}) => {
  const home = daemonHome();
  const agentId = await launch(page, uniqueName("needs"));
  const line = await routeViews(page);
  await page.goto(appPage("/needs-you"));
  const approval = await raiseApproval(home, agentId, "ship deploy");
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
  await expect(page.getByText(`attention item ${approval.id} is not open`)).toBeVisible();
  await expect(row.getByRole("button", { name: "Allow" })).toBeEnabled();

  line.release();
  await expect(row).toHaveCount(0);
});

test("notifies of what opens only while the page is hidden, by agent and kind, never its summary, and opens Needs you from one", async ({
  page,
}) => {
  const home = daemonHome();
  const name = uniqueName("needs");
  const agentId = await launch(page, name);
  await standInForNotifications(page);
  const line = await routeViews(page);
  await page.goto(appPage("/settings"));
  await line.bodied;
  const before = (await openNeeds(home)).length;

  await raiseApproval(home, agentId, `ship shown ${MARKER}`);
  await expect(page).toHaveTitle(badged(before + 1));
  expect(await notificationsMade(page)).toEqual([]);

  await showPage(page, false);
  await raiseApproval(home, agentId, `ship hidden ${MARKER}`);
  const one = { title: name, body: "Approval: needs you" };
  await expect.poll(() => notificationsMade(page)).toEqual([one]);

  // Four open while the page can't hear of them, as over a sleep, and reach it in one body.
  await line.cut();
  await Promise.all(
    [1, 2, 3, 4].map((n) => raiseApproval(home, agentId, `ship batch-${n} ${MARKER}`)),
  );
  line.restore();
  await expect
    .poll(() => notificationsMade(page), { timeout: 20_000 })
    .toEqual([one, { title: "Needs you", body: "4 need you" }]);
  expect(JSON.stringify(await notificationsMade(page))).not.toContain(MARKER);
  expect(await page.title()).not.toContain(MARKER);

  await clickNotification(page, 1);
  await expect(page).toHaveURL(/\/needs-you$/);
  await expect(page.getByRole("heading", { name: "Needs you" })).toBeVisible();
});
