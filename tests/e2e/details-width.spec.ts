import type { Page } from "@playwright/test";
import { dragEdge, edgeOf } from "./panel-edge.ts";
import { expect, terminalFontSize, test, twoFrames, newContext } from "./page.ts";
import { launchProbe } from "./probe.ts";
import { resizesSent } from "./soft-keyboard.ts";

// A panel beside a real terminal, resized by its edge as a person would.

test.use({ viewport: { width: 1600, height: 900 } });

/** The columns the terminal says it has. */
const columnsOf = async (page: Page) =>
  Number.parseInt((await page.locator(".terminal-size").textContent()) ?? "", 10);

/** The width of Details, once they are open, and the terminal's columns. */
async function seen(page: Page) {
  const details = await page.getByRole("complementary", { name: "Details" }).boundingBox();
  return { width: Math.round(details?.width ?? 0), columns: await columnsOf(page) };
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

  const slow = await dragEdge(page, "Details", [-100, -40, -200], 40);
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

  const wide = await dragEdge(page, "Details", [-1500], 1);
  await wide.letGo();
  await expect.poll(async () => (await seen(page)).columns).toBeLessThan(80);
  await settled(page);
  const widest = await seen(page);
  expect(widest.columns).toBeGreaterThanOrEqual(60);
  expect(widest.columns).toBeLessThanOrEqual(63);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);

  // Past the window's own side.
  const out = await dragEdge(page, "Details", [900, 2000], 3);
  await out.letGo();
  await expect.poll(async () => (await seen(page)).width).toBe(320);
  await settled(page);
  expect(sent.length - since).toBe(2);

  await edgeOf(page, "Details").dblclick();
  await expect.poll(async () => (await seen(page)).width).toBe(372);
  await settled(page);
  expect(sent.length - since).toBe(3);
});

test("Details keep the width given them over a narrower window and a reload", async ({ page }) => {
  await launchProbe(page);
  await expect(page.locator(".terminal-size")).toHaveText(/^\d+×\d+/);
  await edgeOf(page, "Details").focus();
  await page.keyboard.down("ArrowLeft");
  for (let n = 0; n < 9; n += 1) await page.keyboard.down("ArrowLeft");
  await settled(page);
  expect((await seen(page)).width).toBe(372);
  await page.keyboard.up("ArrowLeft");
  await expect.poll(async () => (await seen(page)).width).toBe(532);

  await page.setViewportSize({ width: 1300, height: 900 });
  await expect.poll(async () => (await seen(page)).width).toBe(440);
  await page.setViewportSize({ width: 1000, height: 900 });
  await expect(edgeOf(page, "Details")).toHaveCount(0);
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
  const wider = await dragEdge(page, "Details", [-200], 10);
  await wider.letGo();
  await expect.poll(async () => (await seen(page)).width).toBe(572);
  await expect.poll(async () => Number(await terminalFontSize(page))).toBeLessThan(font);
  await settled(page);
  expect((await seen(page)).columns).toBe(columns);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);

  const widest = await dragEdge(page, "Details", [-1500], 10);
  await widest.letGo();
  await settled(page);

  await page.locator(".terminal-well").click();
  await expect.poll(async () => (await seen(page)).columns).toBeLessThan(80);
  await expect.poll(async () => Number(await terminalFontSize(page))).toBe(font);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);
});

test("an upright iPad has Details beside a terminal of 60 columns, until it has no room for both", async ({
  browser,
  page,
}) => {
  await launchProbe(page);
  const context = await newContext(browser, {
    hasTouch: true,
    isMobile: true,
    viewport: { width: 834, height: 1194 },
  });
  const iPad = await context.newPage();
  await iPad.goto(page.url());
  await expect(iPad.locator(".terminal-size")).toHaveText(/^\d+×\d+/);
  await iPad.locator(".terminal-well").tap();
  await settled(iPad);
  const whole = await columnsOf(iPad);
  await iPad.getByRole("button", { name: "Details", exact: true }).tap();
  await expect.poll(async () => (await seen(iPad)).width).toBe(372);
  await expect.poll(async () => (await seen(iPad)).columns).toBeLessThan(whole);
  await settled(iPad);
  expect((await seen(iPad)).columns).toBeGreaterThanOrEqual(60);
  expect(await roomLeft(iPad)).toBeGreaterThanOrEqual(0);
  await expect(iPad.locator(".resize-edge-grip")).toBeVisible();

  const details = iPad.getByRole("complementary", { name: "Details" });
  await iPad.setViewportSize({ width: 760, height: 1194 });
  await expect(details).toHaveCount(0);
  await iPad.setViewportSize({ width: 834, height: 1194 });
  await expect.poll(async () => (await seen(iPad)).width).toBe(372);
  await context.close();
});
