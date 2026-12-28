import type { Browser, CDPSession, Page } from "@playwright/test";
import {
  atBottom,
  expect,
  gliding,
  screen,
  terminalGrid,
  test,
  twoFrames,
  viewportTop,
  newContext,
} from "./page.ts";
import { closeOpenedShells, probe } from "./shell-page.ts";

// Scrolling a shell's own history on its page, by wheel, by finger and by key, over a real holder.
// The gallery's spec has the glide itself, and the key that stops it, on a story.

const PHONE = { hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } };

test.afterEach(({ page }) => closeOpenedShells(page));

test("the wheel over a shell at its prompt scrolls the page's history, and sends its program nothing", async ({
  page,
}) => {
  const program = await probe(page, "--lines=200");
  await page.locator(".terminal-well .xterm-screen").hover();
  const [top, since] = [await viewportTop(page, program.id), program.mark()];
  await page.mouse.wheel(0, -400);
  await expect.poll(() => viewportTop(page, program.id)).toBeLessThan(top);
  // Input is delivered in order: once this key arrives, anything the wheel sent has too.
  await page.keyboard.type("s");
  await expect.poll(() => program.received(since)).toBe(Buffer.from("s").toString("hex"));
});

test("a key the terminal binds takes a scrolled-back view to the bottom, as a typed key does", async ({
  page,
}) => {
  const program = await probe(page, "--lines=200");
  await page.locator(".terminal-well .xterm-screen").hover();
  for (const key of ["Shift+Enter", "F6"]) {
    await page.mouse.wheel(0, -400);
    await expect.poll(() => atBottom(page, program.id)).toBe(false);
    await page.keyboard.press(key);
    await expect.poll(() => atBottom(page, program.id)).toBe(true);
  }
});

test("a terminal's top stays in view when its grid shrinks under the cursor", async ({ page }) => {
  const program = await probe(page, "--lines=400");
  const before = await terminalGrid(page, program.id);
  await page.setViewportSize({ width: 1280, height: 620 });
  await expect.poll(() => terminalGrid(page, program.id)).not.toBe(before);
  await twoFrames(page);
  expect(await page.locator(".terminal-host").evaluate((host) => host.scrollTop)).toBe(0);
});

/** A phone driving a shell whose program printed `lines` lines, at the bottom of them. */
async function phoneDriving(browser: Browser, lines: number) {
  const context = await newContext(browser, PHONE);
  const page = await context.newPage();
  const { id } = await probe(page, `--lines=${lines}`);
  await expect.poll(() => atBottom(page, id)).toBe(true);
  return { context, page, id, cdp: await context.newCDPSession(page) };
}

/** Where a finger starts near the top of the terminal. */
async function finger(page: Page) {
  const box = await page.locator(".terminal-host").boundingBox();
  if (box === null) throw new Error("no terminal on the page");
  return { x: box.x + 60, y: box.y + 20 };
}

/** A quick swipe of 150 px down the terminal: its events are 10 ms apart, however late sent. */
async function flick(page: Page, cdp: CDPSession): Promise<void> {
  const { x, y } = await finger(page);
  const start = Date.now() / 1000;
  const send = (type: "touchStart" | "touchMove" | "touchEnd", step: number) =>
    cdp.send("Input.dispatchTouchEvent", {
      type,
      touchPoints: type === "touchEnd" ? [] : [{ x, y: y + step * 15 }],
      timestamp: start + step * 0.01,
    });
  await send("touchStart", 0);
  for (let step = 1; step <= 10; step++) await send("touchMove", step);
  await send("touchEnd", 11);
}

/** Checks that the glide has stopped: one still going moves the view by a row or more each frame. */
async function stopped(page: Page, id: string): Promise<void> {
  expect(await gliding(page, id)).toBe(false);
  const top = await viewportTop(page, id);
  await twoFrames(page);
  expect(await viewportTop(page, id)).toBe(top);
}

test("a glide stops at once for the next touch", async ({ browser }) => {
  const { context, page, id, cdp } = await phoneDriving(browser, 400);
  await flick(page, cdp);
  await expect.poll(() => gliding(page, id)).toBe(true);
  await cdp.send("Input.dispatchTouchEvent", {
    type: "touchStart",
    touchPoints: [await finger(page)],
  });
  await stopped(page, id);
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await context.close();
});

test("a glide stops at once for a key on the key bar", async ({ browser }) => {
  const { context, page, id, cdp } = await phoneDriving(browser, 400);
  await flick(page, cdp);
  await expect.poll(() => gliding(page, id)).toBe(true);
  await page.getByRole("button", { name: "Up arrow", exact: true }).tap();
  await stopped(page, id);
  await context.close();
});

test("a glide ends once it reaches the top of the history", async ({ browser }) => {
  // A few flicks' worth, so one reaches the top while it still has speed to spare.
  const { context, page, id, cdp } = await phoneDriving(browser, 80);
  for (let i = 0; i < 20 && (await viewportTop(page, id)) > 0; i++) {
    await flick(page, cdp);
    await expect
      .poll(async () => (await viewportTop(page, id)) === 0 || !(await gliding(page, id)), {
        intervals: [20],
      })
      .toBe(true);
  }
  expect(await viewportTop(page, id)).toBe(0);
  expect(await screen(page, id)).toContain("line 1\n");
  // At once, not once it would have slowed to a stop on its own, a second or so later.
  await expect.poll(() => gliding(page, id), { intervals: [20], timeout: 200 }).toBe(false);
  await context.close();
});
