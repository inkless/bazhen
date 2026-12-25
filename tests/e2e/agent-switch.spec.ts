import type { Page } from "@playwright/test";
import { appPage, expect, screen, test } from "./page.ts";
import { launchProbe } from "./probe.ts";

// Going from one agent to another and back, with a daemon slow to answer.

/** How late every answer of the daemon's comes: longer than the page waits before a skeleton. */
const LATE_MS = 600;

test.use({ viewport: { width: 1600, height: 900 } });

async function slowed(page: Page) {
  await page.routeWebSocket(/\/v1\/(views|terminals\/[^/]+\/stream)$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((message) => server.send(message));
    server.onMessage((message) => void setTimeout(() => ws.send(message), LATE_MS));
  });
}

/** Keeps, for each frame from now on, what of an agent's page is drawn, and where its size is. */
const watchFrames = (page: Page) =>
  page.evaluate(`(() => {
    const frames = (globalThis.switchFrames = []);
    const look = () => {
      const size = document.querySelector(".terminal-size > span:last-child");
      frames.push({
        name: document.querySelector(".terminal-head")?.textContent ?? null,
        facts: document.querySelector(".agent-facts")?.textContent ?? null,
        size: size && size.textContent + " at " + size.getBoundingClientRect().left,
      });
      requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  })()`);

type Frame = { name: string | null; facts: string | null; size: string | null };

test("going back to an agent never empties its page, nor moves its size as it is taken over", async ({
  page,
}) => {
  await slowed(page);
  const first = (await launchProbe(page)).agentId;
  const second = (await launchProbe(page)).agentId;
  const line = (id: string) => page.locator(`.agent-line[data-agent="${id}"] .agent-line-open`);
  const well = page.locator(".terminal-well");
  await page.goto(appPage(`/agents/${first}`));
  for (const id of [first, second]) {
    await line(id).click();
    await expect(page).toHaveURL(new RegExp(`/agents/${id}$`));
    await expect.poll(() => screen(page), { timeout: 15_000 }).toContain("key-probe ready");
    // Which is drawn once this terminal is attached, where the screen may be the last one's.
    await expect(page.locator(".terminal-size")).toHaveText(/^\d+×\d+/);
    await expect(well).not.toHaveAttribute("data-watching");
  }

  await watchFrames(page);
  await line(first).click();
  await expect(page).toHaveURL(new RegExp(`/agents/${first}$`));
  await expect(well).toHaveAttribute("data-watching");
  await expect(well).not.toHaveAttribute("data-watching");
  const frames = await page.evaluate<Frame[]>("globalThis.switchFrames");
  expect(frames.filter(({ name, facts }) => name === null || facts === null)).toEqual([]);
  const sizes = [...new Set(frames.map(({ size }) => size))];
  expect(sizes).toEqual([sizes[0]]);
});
