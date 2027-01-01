import type { Page } from "@playwright/test";
import { changedRepository } from "./changed-repository.ts";
import { startDaemon } from "./daemon-process.ts";
import {
  appOrigin,
  closableAgents,
  closeAgents,
  restartableDaemon,
  socketCall,
} from "./daemons.ts";
import { ASKS, type FakeModel, fakeModel } from "./fake-model.ts";
import { expect, screen, test, uniqueName } from "./page.ts";
import { pair, thenStopped } from "./restartable.ts";

// Comments on an agent's changes, sent to a real Claude Code as a Bazhen message through its hook:
// what its model is told, and that whatever else the agent asks is left to the person.

test.use({ viewport: { width: 1600, height: 900 } });
test.beforeEach(() => test.setTimeout(120_000));

/** What Claude Code draws under its prompt, or in its place. */
const SOON = { timeout: 20_000 };

const bar = (page: Page) => page.locator(".changes-bar");
const sendButton = (page: Page) => bar(page).getByRole("button", { name: /^Send to/ });
const terminal = (page: Page) => page.locator(".terminal-well").getByRole("textbox");
const openChanges = (page: Page) =>
  page
    .locator(".terminal-head")
    .getByRole("button", { name: /^Changes/ })
    .click();

/** Says `text` to the agent in its terminal, as the person. */
async function say(page: Page, text: string) {
  await terminal(page).focus();
  await page.keyboard.type(text);
  await expect.poll(() => screen(page), SOON).toContain(text);
  await page.keyboard.press("Enter");
}

/** Comments on the line that was added. */
async function comment(page: Page, words: string) {
  await page
    .locator('diffs-container >> css=[data-column-number="1"][data-line-type$="addition"]')
    .first()
    .click();
  await page.getByRole("textbox", { name: /^Comment on/ }).fill(words);
  await page.getByRole("button", { name: "Add comment" }).click();
  await expect(bar(page)).toContainText("1 comment");
}

/** A Claude Code that has changed a file, on its page, on a model of the test's. */
async function withAgent(page: Page, body: (model: FakeModel) => Promise<void>) {
  const model = await fakeModel();
  const daemon = restartableDaemon();
  // Trusted, as Claude Code asks about a repository that is new to it.
  const cwd = changedRepository();
  startDaemon({ ...daemon, anthropic: model.url, trusted: cwd });
  await thenStopped(daemon, async () => {
    await pair(page, daemon);
    const started = await socketCall(daemon.home, "POST", "/v1/agents", {
      idempotencyKey: crypto.randomUUID(),
      harness: "claude-code",
      cwd,
      name: uniqueName("commented"),
    });
    const agentId = String(Reflect.get(Object(started), "agentId"));
    await page.goto(`${appOrigin(daemon)}/agents/${agentId}`);
    await expect.poll(() => screen(page), SOON).toContain("manual mode on");
    await body(model);
    // Left to the teardown when the test fails.
    await closeAgents(daemon.home, await closableAgents(daemon.home));
  }).finally(model.stop);
}

/** Has `before` happen as the page's comments are about to be posted. */
const beforePost = (page: Page, before: () => Promise<void>) =>
  page.route("**/v1/agents/*/messages", async (route) => {
    if (route.request().method() !== "POST") return route.continue();
    await before();
    await route.continue();
  });

/** The comment as the model is told of it. */
const TOLD = `count.ts, line 1
\`\`\`diff
+export const count = 2;
\`\`\`
Why two?`;

test("comments kept through a reload reach an idle agent as a Bazhen message", async ({ page }) => {
  await withAgent(page, async (model) => {
    await openChanges(page);
    await comment(page, "Why two?");
    await page.reload();
    await expect(bar(page)).toContainText("1 comment");
    await sendButton(page).click();
    await expect(bar(page)).toContainText("1 comment sent at ", SOON);
    await expect(terminal(page)).toBeFocused();
    await expect.poll(() => model.told.length, SOON).toBe(1);
    const [told] = model.told;
    expect(told).toContain("Message for you from Bazhen (msg_");
    expect(told).toContain(
      "The person wrote these comments on your changes, in Bazhen. Please act on them.",
    );
    expect(told).toContain(TOLD);
  });
});

test("comments sent to an agent at work reach it once, after what it does", async ({ page }) => {
  await withAgent(page, async (model) => {
    const reply = model.holdNext();
    await say(page, "Count");
    await expect.poll(() => model.told.length, SOON).toBe(1);
    await openChanges(page);
    await comment(page, "Why two?");
    await sendButton(page).click();
    await expect(bar(page)).toContainText("1 comment sent at ", SOON);
    reply("Counted.");
    await expect.poll(() => model.told.length, SOON).toBe(2);
    expect(model.told[1]).toContain(TOLD);
  });
});

test("comments reach the agent while text is half typed in its prompt, and leave it there", async ({
  page,
}) => {
  await withAgent(page, async (model) => {
    await terminal(page).focus();
    await page.keyboard.type("half a thought");
    await expect.poll(() => screen(page), SOON).toContain("half a thought");
    await openChanges(page);
    await comment(page, "Why two?");
    await sendButton(page).click();
    await expect(bar(page)).toContainText("1 comment sent at ", SOON);
    await expect(terminal(page)).toBeFocused();
    await expect.poll(() => model.told.length, SOON).toBe(1);
    expect(model.told[0]).toContain(TOLD);
    expect(await screen(page)).toContain("half a thought");
  });
});

test("a permission asked as comments are sent stays with the person", async ({ page }) => {
  await withAgent(page, async (model) => {
    const reply = model.holdNext();
    await say(page, "Make a file");
    await expect.poll(() => model.told.length, SOON).toBe(1);
    await beforePost(page, async () => {
      reply({ name: "Bash", input: { command: "touch made", description: "Make it" } });
      await expect.poll(() => screen(page), SOON).toContain("Do you want to proceed?");
    });
    await openChanges(page);
    await comment(page, "Why two?");
    await sendButton(page).click();
    await expect(bar(page)).toContainText("1 comment sent at ", SOON);
    expect(await screen(page)).toContain("Do you want to proceed?");
    expect(model.told.length).toBe(1);
  });
});

test("a question asked as comments are sent stays with the person", async ({ page }) => {
  await withAgent(page, async (model) => {
    const reply = model.holdNext();
    await say(page, "Ask me");
    await expect.poll(() => model.told.length, SOON).toBe(1);
    await beforePost(page, async () => {
      reply(ASKS);
      await expect.poll(() => screen(page), SOON).toContain("Which database");
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("ArrowDown");
      await expect.poll(() => screen(page), SOON).toMatch(/❯ 3\./);
    });
    await openChanges(page);
    await comment(page, "Why two?");
    await sendButton(page).click();
    await expect(bar(page)).toContainText("1 comment sent at ", SOON);
    expect(await screen(page)).toContain("Which database");
    expect(model.told.length).toBe(1);
  });
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test("comments are sent from their tab, and the agent's terminal comes back", async ({
    page,
  }) => {
    await withAgent(page, async (model) => {
      await page.getByRole("tab", { name: /^Changes/ }).click();
      await comment(page, "Why two?");
      await sendButton(page).click();
      await expect.poll(() => model.told.length, SOON).toBe(1);
      expect(model.told[0]).toContain(TOLD);
      await expect(page.locator(".terminal-well")).toBeVisible();
      await expect(terminal(page)).toBeFocused();
      await page.getByRole("tab", { name: /^Changes/ }).click();
      await expect(bar(page)).toHaveCount(0);
    });
  });
});
