import type { Page } from "@playwright/test";
import { changedRepository } from "./changed-repository.ts";
import { dragEdge } from "./panel-edge.ts";
import { expect, startAgent, test, twoFrames, uniqueName } from "./page.ts";
import { launchProbeIn } from "./probe.ts";
import { resizesSent } from "./soft-keyboard.ts";

// What an agent changed in the code, beside its real terminal: read by the daemon from a real
// repository, and drawn in half of the terminal's room until resized.

// Wide enough for the fleet, and for the terminal with a panel beside it.
test.use({ viewport: { width: 1440, height: 900 } });

const button = (page: Page, name: RegExp) =>
  page.locator(".terminal-head").getByRole("button", { name });
const changes = (page: Page) => page.locator(".changes");
const well = (page: Page) => page.locator(".terminal-well");

/** The columns the terminal says it has. */
const columns = async (page: Page) =>
  Number.parseInt((await page.locator(".terminal-size").textContent()) ?? "", 10);

/** How far the terminal's last column is inside what shows of it, in px: under 0, it is cut off. */
async function roomLeft(page: Page) {
  const text = await well(page).locator(".xterm-screen").boundingBox();
  const box = await well(page).boundingBox();
  const end = (of: typeof box) => (of?.x ?? 0) + (of?.width ?? 0);
  return end(box) - end(text);
}

/** Resolves once a resize there was reason for has been sent. */
async function settled(page: Page) {
  await twoFrames(page);
  await page.waitForTimeout(500);
}

/** The page of an agent in a changed repository, its terminal typed in; answers the resizes sent. */
async function opened(page: Page) {
  await launchProbeIn(page, changedRepository());
  const sent = resizesSent(page);
  await page.reload();
  await expect(page.locator(".terminal-size")).toHaveText(/^\d+×\d+/);
  await well(page).click();
  await settled(page);
  return sent;
}

test("changes take half of the terminal's room and give it back, each in one resize", async ({
  page,
}) => {
  const sent = await opened(page);
  await button(page, /^Details/).click();
  await settled(page);
  const whole = await columns(page);
  const since = sent.length;

  await button(page, /^Changes/).click();
  await expect(changes(page)).toContainText("export const count = 2;");
  await settled(page);
  const half = await columns(page);
  expect(half).toBeGreaterThan(whole * 0.4);
  expect(half).toBeLessThan(whole * 0.55);
  expect(sent.length - since).toBe(1);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);

  await button(page, /^Changes/).click();
  await expect(changes(page)).toHaveCount(0);
  await settled(page);
  expect([await columns(page), sent.length - since]).toEqual([whole, 2]);
});

test("a drag of Changes' edge resizes the terminal once, to 60 columns at the least, and Details keep their own width", async ({
  page,
}) => {
  const sent = await opened(page);
  const width = async () =>
    Math.round((await page.locator(".right-panel").boundingBox())?.width ?? 0);
  const details = await width();
  await button(page, /^Changes/).click();
  await expect(changes(page)).toContainText("export const count = 2;");
  await settled(page);
  const half = await width();
  const since = sent.length;

  const narrower = await dragEdge(page, "Changes", [60, 20, 100], 20);
  await settled(page);
  expect([await width(), sent.length - since]).toEqual([half, 0]);
  await narrower.letGo();
  await expect.poll(width).toBe(half - 100);
  await settled(page);
  expect(sent.length - since).toBe(1);

  const wide = await dragEdge(page, "Changes", [-1200], 1);
  await wide.letGo();
  await settled(page);
  const widest = await width();
  expect(widest).toBeGreaterThan(half);
  expect(await columns(page)).toBeGreaterThanOrEqual(60);
  expect(await columns(page)).toBeLessThanOrEqual(63);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);
  expect(sent.length - since).toBe(2);

  await button(page, /^Details/).click();
  await expect.poll(width).toBe(details);
  await page.reload();
  await button(page, /^Changes/).click();
  await expect.poll(width).toBe(widest);
});

test("Changes and Details take turns beside the terminal, each in one resize", async ({ page }) => {
  const sent = await opened(page);
  const details = page.getByRole("complementary", { name: "Details" });
  await expect(details).toBeVisible();
  const since = sent.length;
  const seen: unknown[] = [];
  for (const name of [/^Changes/, /^Details/]) {
    await button(page, name).click();
    await settled(page);
    seen.push([await changes(page).count(), await details.count(), sent.length - since]);
    expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);
    await expect(well(page).getByRole("textbox")).toBeFocused();
  }
  expect(seen).toEqual([
    [1, 0, 1],
    [0, 1, 2],
  ]);
});

test("a saved and a half-typed comment outlast Details in the place of Changes, full size, a narrow window and another agent", async ({
  page,
}) => {
  await opened(page);
  const { pathname } = new URL(page.url());
  const other = await startAgent(page, uniqueName("other"), changedRepository());
  const inRail = (id: string) =>
    page
      .getByRole("navigation", { name: "Rail" })
      .locator(`[data-agent="${id}"]`)
      .getByRole("button")
      .first();
  const field = changes(page).getByRole("textbox", { name: /^Comment on/ });
  const saved = changes(page).locator(".changes-note-text");
  const number = (n: number) => changes(page).locator("[data-column-number]").nth(n);
  const areBoth = async () => {
    await expect(saved).toHaveText(["Why one?"]);
    await expect(field).toHaveValue("Half a thou");
  };
  await button(page, /^Changes/).click();
  await number(0).click();
  await field.fill("Why one?");
  await changes(page).getByRole("button", { name: "Add comment" }).click();
  await number(1).click();
  await field.pressSequentially("Half a thou");
  await areBoth();

  await button(page, /^Details/).click();
  await expect(changes(page)).toHaveCount(0);
  await button(page, /^Changes/).click();
  await areBoth();

  await changes(page).getByRole("button", { name: "Full size" }).click();
  await expect(well(page)).toBeHidden();
  await areBoth();
  await changes(page).getByRole("button", { name: "Back to its size" }).click();
  await expect(well(page)).toBeVisible();
  await areBoth();

  await page.setViewportSize({ width: 860, height: 900 });
  await expect(changes(page)).toHaveCount(0);
  await page.setViewportSize({ width: 1440, height: 900 });
  await areBoth();

  await inRail(other).click();
  await expect(page).toHaveURL(new RegExp(`/agents/${other}$`));
  await expect(changes(page)).toContainText("export const count = 2;");
  await expect(saved).toHaveCount(0);
  await expect(field).toHaveCount(0);
  await inRail(pathname.split("/").at(-1) ?? "").click();
  await expect(page).toHaveURL(new RegExp(`${pathname}$`));
  await areBoth();
});

/** Where each line and number of Changes is. */
const placesOf = (page: Page) =>
  changes(page)
    .locator("[data-line], [data-column-number]")
    .evaluateAll((all) => all.map((one) => JSON.stringify(one.getBoundingClientRect())));

/** The start of the + that shows, just inside it, and whether it ends before the digits. */
async function plusOf(page: Page) {
  const number = changes(page).locator("[data-offers-comment]");
  await expect(number).toHaveCount(1);
  return number.evaluate((cell) => {
    const { ownerDocument: shown } = cell;
    const view = shown.defaultView;
    if (view === null) throw new Error("The + is on no page");
    const { insetInlineStart, inlineSize } = view.getComputedStyle(cell, "::after");
    const { x, y } = cell.getBoundingClientRect();
    const digits = shown.createRange();
    digits.selectNodeContents(cell.querySelector("[data-line-number-content]") ?? cell);
    const start = x + Number.parseFloat(insetInlineStart);
    const isClear = start + Number.parseFloat(inlineSize) <= digits.getBoundingClientRect().x + 0.5;
    return { x: start + 1, y: y + 10, isClear };
  });
}

const fieldOf = (page: Page) => changes(page).getByRole("textbox", { name: /^Comment on/ });
const pickedLines = (page: Page) => changes(page).locator("[data-line][data-selected-line]");

test("a + beside the line pointed at opens a comment on it, or on the lines dragged over from it, and moves nothing", async ({
  page,
}) => {
  await opened(page);
  await button(page, /^Changes/).click();
  const line = (n: number) => changes(page).locator("[data-line]").nth(n);
  await expect(line(1)).toContainText("export const count = 2;");
  await settled(page);
  const before = await placesOf(page);
  await line(1).hover();
  const plus = await plusOf(page);
  expect([plus.isClear, await placesOf(page)]).toEqual([true, before]);

  await page.mouse.click(plus.x, plus.y);
  await expect(fieldOf(page)).toBeFocused();
  await expect(pickedLines(page)).toHaveCount(1);
  await changes(page).getByRole("button", { name: "Cancel" }).click();
  await expect(fieldOf(page)).toHaveCount(0);

  await line(0).hover();
  const from = await plusOf(page);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await line(1).hover();
  await page.mouse.up();
  await expect(fieldOf(page)).toBeFocused();
  await expect(pickedLines(page)).toHaveCount(2);
});

test.describe("by finger", () => {
  test.use({ hasTouch: true, isMobile: true });

  test("a tap on a line shows its +, which opens a comment beside the edge that resizes Changes", async ({
    page,
  }) => {
    await opened(page);
    await button(page, /^Changes/).click();
    const line = changes(page).locator("[data-line]").nth(1);
    await expect(line).toContainText("export const count = 2;");
    await expect(page.getByRole("separator", { name: "Width of Changes" })).toBeVisible();
    await settled(page);
    await line.tap();
    const plus = await plusOf(page);
    expect(plus.isClear).toBe(true);
    await expect(fieldOf(page)).toHaveCount(0);
    await page.touchscreen.tap(plus.x, plus.y);
    await expect(fieldOf(page)).toBeFocused();
  });
});

for (const panel of ["Changes", "Details"]) {
  test(`${panel} at full size cover the terminal, which is never resized, and give it back`, async ({
    page,
  }) => {
    const sent = await opened(page);
    const toggle = button(page, new RegExp(`^${panel}`));
    if ((await toggle.getAttribute("aria-pressed")) === "false") await toggle.click();
    const region = page.locator(".right-panel");
    await region.getByRole("button", { name: "Full size" }).waitFor();
    await settled(page);
    const before = { box: await region.boundingBox(), columns: await columns(page) };
    const since = sent.length;

    await region.getByRole("button", { name: "Full size" }).click();
    await expect(well(page)).toBeHidden();
    const line = await page.locator(".bz-shell-line").boundingBox();
    const full = await region.boundingBox();
    expect([full?.x, full?.width]).toEqual([line?.x, line?.width]);
    await region.getByRole("button", { name: "Back to its size" }).click();
    await expect(well(page)).toBeVisible();
    await settled(page);
    expect(await region.boundingBox()).toEqual(before.box);
    expect([await columns(page), sent.length - since]).toEqual([before.columns, 0]);

    // Escape in a panel goes to the terminal, so it brings that back in view.
    await region.getByRole("button", { name: "Full size" }).click();
    await page.keyboard.press("Escape");
    await expect(well(page).getByRole("textbox")).toBeFocused();
    await expect(region).toBeVisible();
  });
}

test("changes with no room beside the terminal cover it, and go beside it once there is", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const sent = await opened(page);
  const since = sent.length;
  await button(page, /^Changes/).click();
  await expect(changes(page)).toContainText("export const count = 2;");
  await expect(well(page)).toBeHidden();
  await expect(changes(page).getByRole("button", { name: "Back to its size" })).toHaveCount(0);
  await settled(page);
  expect(sent.length - since).toBe(0);

  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(well(page)).toBeVisible();
  await expect(changes(page)).toBeVisible();
  await settled(page);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);
});

for (const panel of ["Changes", "Details"]) {
  test(`the × of ${panel} hides it, and typing goes to the agent's terminal`, async ({ page }) => {
    await opened(page);
    const toggle = button(page, new RegExp(`^${panel}`));
    if ((await toggle.getAttribute("aria-pressed")) === "false") await toggle.click();
    const hide = page.getByRole("button", { name: `Hide ${panel}` });
    for (const press of [() => hide.click(), () => hide.press("Enter")]) {
      await expect(toggle).toHaveAttribute("aria-pressed", "true");
      await press();
      await expect(hide).toHaveCount(0);
      await expect(well(page).getByRole("textbox")).toBeFocused();
      await toggle.click();
    }
  });
}
