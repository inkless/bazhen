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

// Comments on an agent's changes, sent to a real Claude Code through its prompt: what its model is
// told, and that whatever else the agent asks is left to the person.

// Cookies aren't kept apart by port, so the run's own pairing would be sent to this daemon too.
test.use({ storageState: { cookies: [], origins: [] }, viewport: { width: 1600, height: 900 } });
test.beforeEach(() => test.setTimeout(120_000));

const PASTE = "\u001B[200~";
const SEND = "\u0018\u0013";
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

/** Has `before` happen as the page is about to send its terminal what starts with `keys`. */
const beforeKeys = (page: Page, keys: string, before: () => Promise<void>) =>
  page.routeWebSocket(/\/v1\/terminals\//, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((message) => {
      if (typeof message === "string" || !message.toString().startsWith(keys)) {
        server.send(message);
        return;
      }
      void before().then(() => server.send(message));
    });
    server.onMessage((message) => ws.send(message));
  });

/** The comment as the model is told of it. */
const TOLD = `count.ts, line 1
\`\`\`diff
+export const count = 2;
\`\`\`
Why two?`;

test("comments kept through a reload reach an idle agent as the person's words", async ({
  page,
}) => {
  await withAgent(page, async (model) => {
    await openChanges(page);
    await comment(page, "Why two?");
    await page.reload();
    await expect(bar(page)).toContainText("1 comment");
    await sendButton(page).click();
    await expect(bar(page)).toContainText("1 comment sent at ", SOON);
    await expect(terminal(page)).toBeFocused();
    await expect.poll(() => model.told.length, SOON).toBe(1);
    expect(model.told).toEqual([expect.stringContaining(TOLD)]);
    expect(model.told[0]?.trimStart()).toMatch(/^Please act on my comments on your changes\./m);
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

test("comments aren't sent along with what is half typed in the prompt", async ({ page }) => {
  await withAgent(page, async (model) => {
    await terminal(page).focus();
    await page.keyboard.type("half a thought");
    await expect.poll(() => screen(page), SOON).toContain("half a thought");
    await openChanges(page);
    await comment(page, "Why two?");
    await sendButton(page).click();
    await expect(bar(page)).toContainText(" has text in its prompt.", SOON);
    await expect(bar(page)).toContainText("1 comment");
    expect(await screen(page)).not.toContain("Please act");
    expect(model.told).toEqual([]);
  });
});

for (const [what, keys] of [
  ["pasted", PASTE],
  ["sent", SEND],
] as const) {
  test(`a permission asked for as comments are ${what} waits for the person`, async ({ page }) => {
    await withAgent(page, async (model) => {
      const reply = model.holdNext();
      await say(page, "Make a file");
      await expect.poll(() => model.told.length, SOON).toBe(1);
      await beforeKeys(page, keys, async () => {
        reply({ name: "Bash", input: { command: "touch made", description: "Make it" } });
        await expect.poll(() => screen(page), SOON).toContain("Do you want to proceed?");
      });
      await page.reload();
      await openChanges(page);
      await comment(page, "Why two?");
      await sendButton(page).click();
      await expect(bar(page)).toContainText(" asked something while this was being sent.", {
        timeout: 30_000,
      });
      await expect(bar(page)).toContainText("1 comment");
      expect(await screen(page)).toContain("Do you want to proceed?");
      expect(model.told.length).toBe(1);
    });
  });

  test(`a question asked as comments are ${what} waits for the person`, async ({ page }) => {
    await withAgent(page, async (model) => {
      const reply = model.holdNext();
      await say(page, "Ask me");
      await expect.poll(() => model.told.length, SOON).toBe(1);
      await beforeKeys(page, keys, async () => {
        reply(ASKS);
        await expect.poll(() => screen(page), SOON).toContain("Which database");
        await page.keyboard.press("ArrowDown");
        await page.keyboard.press("ArrowDown");
        await expect.poll(() => screen(page), SOON).toMatch(/❯ 3\./);
      });
      await page.reload();
      await openChanges(page);
      await comment(page, "Why two?");
      await sendButton(page).click();
      await expect(bar(page)).toContainText(" asked something while this was being sent.", {
        timeout: 30_000,
      });
      await expect(bar(page)).toContainText("1 comment");
      expect(await screen(page)).toContain("Which database");
      expect(model.told.length).toBe(1);
    });
  });
}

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
