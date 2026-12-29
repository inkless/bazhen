import type { Locator, Page } from "@playwright/test";
import {
  appPage,
  expect,
  SHELL_STEPS,
  startAgent,
  test,
  twoFrames,
  uniqueName,
  withConfig,
} from "./page.ts";
import { closeOpenedShells, openShell } from "./shell-page.ts";
import { resizesSent } from "./soft-keyboard.ts";

// An agent's shells under its terminal or at its right, both real terminals: each is drawn once, and
// resized once for each change, whatever moves or resizes what is beside it.

test.use({ viewport: { width: 1440, height: 900 } });

test.afterEach(({ page }) => closeOpenedShells(page));

/** Resolves once a resize there was reason for has been sent. */
async function settled(page: Page) {
  await twoFrames(page);
  await page.waitForTimeout(500);
}

/** How far a terminal's last column and row are inside what shows of it, in px: under 0, one is cut. */
async function spareOf(pane: Locator) {
  const text = await pane.locator(".xterm-screen").boundingBox();
  const well = await pane.locator(".terminal-well").boundingBox();
  const end = (box: typeof well) => ({
    x: (box?.x ?? 0) + (box?.width ?? 0),
    y: (box?.y ?? 0) + (box?.height ?? 0),
  });
  return Math.min(end(well).x - end(text).x, end(well).y - end(text).y);
}

/** An agent's page with `count` shells, its terminal and one's typed in, so that each has all its room. */
async function opened(page: Page, count = 1) {
  const sent = resizesSent(page);
  const agentId = await startAgent(page, uniqueName("places"));
  for (let n = 0; n < count; n += 1) await openShell(page, { linkedAgentId: agentId });
  await page.goto(appPage(`/agents/${agentId}`));
  const main = page.locator(".docked-room-main");
  const dock = page.getByRole("complementary", { name: "Shells for this agent" });
  for (const pane of [main, dock]) {
    await pane.getByRole("textbox", { name: "Terminal input" }).focus();
    await page.keyboard.type("x");
    await expect(pane.locator(".terminal-size")).toHaveAttribute("data-driving", "true");
  }
  await settled(page);
  await page.evaluate(
    `for (const host of document.querySelectorAll(".terminal-host")) host.dataset.drawn = "once"`,
  );
  /** What has to be so after every change: the same terminals, none cut off, and the shell typed in. */
  const holds = async () => {
    await expect(page.locator('.terminal-host[data-drawn="once"]')).toHaveCount(2);
    expect(await spareOf(dock)).toBeGreaterThanOrEqual(0);
    await expect(dock.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  };
  const press = async (name: string) => {
    await dock.getByRole("button", { name, exact: true }).click();
    await settled(page);
  };
  return { sent, main, dock, holds, press };
}

const sizeOf = (pane: Locator) => pane.locator(".terminal-size").textContent();

test("Shells move to the right of the terminal and back under it, each terminal resized once and drawn once", async ({
  page,
}) => {
  const { sent, main, dock, holds, press } = await opened(page);
  const details = page.getByRole("complementary", { name: "Details" });
  if ((await details.count()) > 0)
    await details.getByRole("button", { name: "Hide Details" }).click();
  await settled(page);
  await dock.getByRole("textbox", { name: "Terminal input" }).focus();
  const before = [await sizeOf(main), await sizeOf(dock)];
  const since = sent.length;

  await press("Move to the right");
  await holds();
  const [left, right] = [await main.boundingBox(), await dock.boundingBox()];
  expect([right?.y, right?.height]).toEqual([left?.y, left?.height]);
  expect(right?.x).toBe((left?.x ?? 0) + (left?.width ?? 0));
  expect(await spareOf(main)).toBeGreaterThanOrEqual(0);
  expect(sent.length - since).toBe(2);

  await press("Move to the bottom");
  await holds();
  expect([await sizeOf(main), await sizeOf(dock), sent.length - since]).toEqual([...before, 4]);
});

for (const place of ["bottom", "right"]) {
  test(`Shells at the ${place} at full size cover the terminal, which is never resized, and give it back`, async ({
    page,
  }) => {
    const { sent, main, dock, holds, press } = await opened(page);
    if (place === "right") await press("Move to the right");
    const before = [await sizeOf(main), await sizeOf(dock), await dock.boundingBox()];
    const since = sent.length;

    await press("Full size");
    await holds();
    await expect(main).toBeHidden();
    const line = await page.locator(".bz-shell-line").boundingBox();
    const full = await dock.boundingBox();
    expect([full?.x, full?.width]).toEqual([line?.x, line?.width]);
    expect(await sizeOf(main)).toBe(before[0]);

    await press("Back to its size");
    await holds();
    await expect(main).toBeVisible();
    expect([await sizeOf(main), await sizeOf(dock), await dock.boundingBox()]).toEqual(before);
    // The shell's own, there and back.
    expect(sent.length - since).toBe(2);
  });
}

test("+ Shell here has its words where they fit beside the tabs, and its + alone where they don't", async ({
  page,
}) => {
  const { dock, press } = await opened(page, 4);
  const button = dock.getByRole("button", { name: "+ Shell here", exact: true });
  const wordsShow = () =>
    button.evaluate((element) => {
      const [label, words] = [".button-label", ".dock-new-words"].map((part) =>
        element.querySelector(part)?.getBoundingClientRect(),
      );
      return (
        (words?.top ?? 0) < (label?.bottom ?? 0) && (words?.right ?? 0) <= (label?.right ?? 0) + 1
      );
    });
  await press("Full size");
  expect(await wordsShow()).toBe(true);
  await press("Back to its size");

  await press("Move to the right");
  expect(await wordsShow()).toBe(false);
  const [plus, corner] = [
    await button.boundingBox(),
    await dock.getByRole("button", { name: "Move to the bottom" }).boundingBox(),
  ];
  expect((plus?.x ?? 0) + (plus?.width ?? 0)).toBeLessThanOrEqual(corner?.x ?? 0);
  await button.click({ trial: true });
});

test("a drag of Shells' top edge resizes each terminal once, as it is let go, and is kept", async ({
  page,
}) => {
  const { sent, main, dock, holds } = await opened(page);
  const edge = page.getByRole("separator", { name: "Height of Shells" });
  const height = async () => Math.round((await dock.boundingBox())?.height ?? 0);
  const usual = await height();
  const since = sent.length;
  const box = await edge.boundingBox();
  const at = { x: (box?.x ?? 0) + 200, y: (box?.y ?? 0) + (box?.height ?? 0) / 2 };

  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
  for (const by of [-40, -10, -120]) await page.mouse.move(at.x, at.y + by, { steps: 20 });
  await settled(page);
  expect([await height(), sent.length - since]).toEqual([usual, 0]);
  await page.mouse.up();
  await expect.poll(height).toBe(usual + 120);
  await settled(page);
  await holds();
  expect(sent.length - since).toBe(2);

  // As high as it can go, the terminal over it keeps the least it can be read in.
  await page.mouse.move(at.x, at.y - 120);
  await page.mouse.down();
  await page.mouse.move(at.x, 0, { steps: 5 });
  await page.mouse.up();
  await settled(page);
  await holds();
  expect(await spareOf(main)).toBeGreaterThanOrEqual(0);
  const highest = await height();
  expect(highest).toBeGreaterThan(usual + 120);
  await page.reload();
  await expect.poll(height).toBe(highest);

  await edge.dblclick();
  await expect.poll(height).toBe(usual);
});

test("the shell shown has its tab in view in a row that pans, picked by a key or moved to a narrower place", async ({
  page,
}) => {
  await withConfig(SHELL_STEPS, async () => {
    const { dock, press } = await opened(page, 5);
    const tabs = dock.getByRole("tab");
    const picked = dock.getByRole("tab", { selected: true });
    await press("Move to the right");
    await tabs.first().click();
    for (let n = 1; n < 5; n += 1) {
      await page.keyboard.press("Control+Alt+Shift+ArrowRight");
      await expect(tabs.nth(n)).toHaveAttribute("aria-selected", "true");
      await expect(picked).toBeInViewport({ ratio: 0.99 });
    }
    await page.keyboard.press("Control+Alt+Shift+ArrowRight");
    await expect(tabs.first()).toBeInViewport({ ratio: 0.99 });

    await press("Move to the bottom");
    await tabs.last().click();
    await press("Move to the right");
    await expect(picked).toBeInViewport({ ratio: 0.99 });
  });
});
