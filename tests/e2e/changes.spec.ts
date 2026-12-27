import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { workDir } from "./env.ts";
import { expect, test, twoFrames, uniqueName } from "./page.ts";
import { launchProbeIn } from "./probe.ts";
import { resizesSent } from "./soft-keyboard.ts";

// What an agent changed in the code, beside its real terminal: read by the daemon from a real
// repository, and drawn in half of the terminal's room.

// Wide enough for both halves without Details, and not with them.
test.use({ viewport: { width: 1440, height: 900 } });

/** A repository with one file committed, then changed. */
function changedRepository(): string {
  const dir = join(workDir(), uniqueName("changed"));
  mkdirSync(dir);
  const git = (...args: string[]) =>
    execFileSync("git", ["-c", "user.name=e2e", "-c", "user.email=e2e@localhost", ...args], {
      cwd: dir,
    });
  git("init", "--quiet", "--initial-branch=main");
  writeFileSync(join(dir, "count.ts"), "export const count = 1;\n");
  git("add", "count.ts");
  git("commit", "--quiet", "--no-gpg-sign", "--message=one");
  writeFileSync(join(dir, "count.ts"), "export const count = 2;\n");
  return dir;
}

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

test("changes shown where Details leave no room for both give the terminal its half as Details go", async ({
  page,
}) => {
  const sent = await opened(page);
  const since = sent.length;
  await button(page, /^Changes/).click();
  await expect(changes(page)).toContainText("export const count = 2;");
  await expect(well(page)).toBeHidden();
  await settled(page);
  expect(sent.length - since).toBe(0);

  await button(page, /^Details/).click();
  await expect(well(page)).toBeVisible();
  await expect(changes(page)).toBeVisible();
  await settled(page);
  expect(sent.length - since).toBe(1);
  expect(await roomLeft(page)).toBeGreaterThanOrEqual(0);
});

test("the changes' size button brings the terminal back beside them with no room for both", async ({
  page,
}) => {
  await opened(page);
  await button(page, /^Changes/).click();
  await expect(well(page)).toBeHidden();
  await changes(page).getByRole("button", { name: "Back to its size" }).click();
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
