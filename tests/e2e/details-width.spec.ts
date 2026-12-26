import type { Page } from "@playwright/test";
import { expect, terminalFontSize, test, twoFrames } from "./page.ts";
import { launchProbe } from "./probe.ts";
import { resizesSent } from "./soft-keyboard.ts";

// Details beside a real terminal, resized by their edge as a person would.

test.use({ viewport: { width: 1600, height: 900 } });

const edgeOf = (page: Page) => page.getByRole("separator", { name: "Width of Details" });

/** The width of Details, and the columns the terminal says it has. */
async function seen(page: Page) {
  const details = await page.getByRole("complementary", { name: "Details" }).boundingBox();
  const size = await page.locator(".terminal-size").textContent();
  return { width: Math.round(details?.width ?? 0), columns: Number.parseInt(size ?? "", 10) };
}

/** How far the terminal's last column is inside what shows of it, in px: under 0, it is cut off. */
async function roomLeft(page: Page) {
  const text = await page.locator(".terminal-well .xterm-screen").boundingBox();
  const well = await page.locator(".terminal-well").boundingBox();
  const end = (box: typeof well) => (box?.x ?? 0) + (box?.width ?? 0);
  return end(well) - end(text);
}

/** Resolves once a resize there was reason for has been sent. */
async function settled(page: Page) {
  await twoFrames(page);
  await page.waitForTimeout(500);
}

/** Presses the edge, moves the pointer to each x of `path` in `steps` moves, and lets it go. */
async function drag(page: Page, path: readonly number[], steps: number) {
  const box = await edgeOf(page).boundingBox();
  const at = { x: (box?.x ?? 0) + (box?.width ?? 0) / 2, y: 450 };
  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
  for (const by of path) await page.mouse.move(at.x + by, at.y, { steps });
  return { letGo: () => page.mouse.up() };
}

test("a drag of Details' edge resizes the terminal once, as it is let go", async ({ page }) => {
  const program = await launchProbe(page);
  const sent = resizesSent(page);
  await page.reload();
  await expect(page.locator(".terminal-size")).toHaveText(/^\d+×\d+/);
  await page.locator(".terminal-well").click();
  await settled(page);
  const usual = await seen(page);
  expect(usual.width).toBe(372);
  const since = sent.length;

  const slow = await drag(page, [-100, -40, -200], 40);
  await settled(page);
  expect([await seen(page), sent.length - since]).toEqual([usual, 0]);
  await slow.letGo();
  await expect.poll(async () => (await seen(page)).width).toBe(572);
  await expect.poll(async () => (await seen(page)).columns).toBeLessThan(usual.columns);
  await settled(page);
  expect(sent.length - since).toBe(1);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);

  // The drag left focus in the terminal, so what is typed next reaches the program.
  const mark = program.mark();
  await page.keyboard.type("k");
  await expect.poll(() => program.received(mark)).toBe("6b");
});

test("Details' edge stops at both limits, wherever the pointer is let go", async ({ page }) => {
  await launchProbe(page);
  const sent = resizesSent(page);
  await page.reload();
  await expect(page.locator(".terminal-size")).toHaveText(/^\d+×\d+/);
  await page.locator(".terminal-well").click();
  await settled(page);
  const since = sent.length;

  const wide = await drag(page, [-1500], 1);
  await wide.letGo();
  await expect.poll(async () => (await seen(page)).columns).toBeLessThan(80);
  await settled(page);
  const widest = await seen(page);
  expect(widest.columns).toBeGreaterThanOrEqual(60);
  expect(widest.columns).toBeLessThanOrEqual(63);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);

  // Past the window's own side.
  const out = await drag(page, [900, 2000], 3);
  await out.letGo();
  await expect.poll(async () => (await seen(page)).width).toBe(320);
  await settled(page);
  expect(sent.length - since).toBe(2);

  await edgeOf(page).dblclick();
  await expect.poll(async () => (await seen(page)).width).toBe(372);
  await settled(page);
  expect(sent.length - since).toBe(3);
});

test("Details keep the width given them over a narrower window and a reload", async ({ page }) => {
  await launchProbe(page);
  await expect(page.locator(".terminal-size")).toHaveText(/^\d+×\d+/);
  await edgeOf(page).focus();
  await page.keyboard.down("ArrowLeft");
  for (let n = 0; n < 9; n += 1) await page.keyboard.down("ArrowLeft");
  await settled(page);
  expect((await seen(page)).width).toBe(372);
  await page.keyboard.up("ArrowLeft");
  await expect.poll(async () => (await seen(page)).width).toBe(532);

  await page.setViewportSize({ width: 1300, height: 900 });
  await expect.poll(async () => (await seen(page)).width).toBeLessThan(420);
  await page.setViewportSize({ width: 1000, height: 900 });
  await expect(edgeOf(page)).toHaveCount(0);
  await page.setViewportSize({ width: 1600, height: 900 });
  await expect.poll(async () => (await seen(page)).width).toBe(532);
  await page.reload();
  await expect.poll(async () => (await seen(page)).width).toBe(532);
});

test("a terminal nobody took over on this page keeps its size as Details grow, drawn smaller, until a click", async ({
  page,
}) => {
  await launchProbe(page);
  await page.reload();
  await expect(page.locator(".terminal-size")).toHaveText(/^\d+×\d+/);
  await settled(page);
  const { columns } = await seen(page);
  const font = Number(await terminalFontSize(page));
  const wider = await drag(page, [-200], 10);
  await wider.letGo();
  await expect.poll(async () => (await seen(page)).width).toBe(572);
  await expect.poll(async () => Number(await terminalFontSize(page))).toBeLessThan(font);
  await settled(page);
  expect((await seen(page)).columns).toBe(columns);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);

  const widest = await drag(page, [-1500], 10);
  await widest.letGo();
  await settled(page);

  await page.locator(".terminal-well").click();
  await expect.poll(async () => (await seen(page)).columns).toBeLessThan(80);
  await expect.poll(async () => Number(await terminalFontSize(page))).toBe(font);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);
});
