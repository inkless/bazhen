import type { Page } from "@playwright/test";
import { appPage, expect, screen, test } from "./page.ts";
import { launchProbe } from "./probe.ts";

// The new app's page of an agent, end to end: the page, the daemon and a holder. The agent's
// program is the key probe, which logs exactly the bytes it receives.

const hex = (text: string) => Buffer.from(text, "latin1").toString("hex");

/** Opens the page of a new agent that runs the key probe, and focuses its terminal. */
async function agent(page: Page, ...options: string[]) {
  const program = await launchProbe(page, ...options);
  await page.goto(appPage(`/agents/${program.agentId}`));
  // With no terminal, what the page says instead, so that a failure shows why.
  const shown = async () => (await screen(page)) || (await page.locator("body").innerText());
  await expect.poll(shown, { timeout: 15_000 }).toContain("key-probe ready");
  await page.getByRole("textbox", { name: "Terminal input" }).focus();
  return program;
}

test("an agent's page shows its live terminal, and typing there drives it", async ({ page }) => {
  const program = await agent(page);
  const since = program.mark();
  await page.keyboard.press("Shift+Enter");
  await page.keyboard.type("x");
  await expect.poll(() => program.received(since)).toContain(hex("\x1b\rx"));
  await expect(page.locator(".terminal-size")).toContainText("this window");
});

test("the wheel over an agent's alternate screen sends its program nothing", async ({ page }) => {
  const program = await agent(page, "--alternate-on-key");
  await page.keyboard.type("!");
  await expect.poll(() => screen(page)).toContain("on the alternate screen");
  await page.locator(".terminal-well .xterm-screen").hover();
  const since = program.mark();
  await page.mouse.wheel(0, -400);
  // Input is delivered in order: once this key arrives, anything the wheel sent has too.
  await page.keyboard.type("s");
  await expect.poll(() => program.received(since)).toContain(hex("s"));
  expect(program.received(since)).toBe(hex("s"));
});
