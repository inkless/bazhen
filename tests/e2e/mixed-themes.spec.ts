import type { Page } from "@playwright/test";
import { workDir } from "./env.ts";
import { appPage, expect, post, test } from "./page.ts";
import { closeOpenedShells, openShell } from "./shell-page.ts";

// The controls over a terminal are readable with the app in the other theme.

test.afterEach(({ page }) => closeOpenedShells(page));

const MIXES = [
  { app: "light", terminal: "dark" },
  { app: "dark", terminal: "light" },
] as const;

const wearing = (page: Page, theme: string) =>
  page.addInitScript({ content: `localStorage.setItem("bazhen.theme", "${theme}");` });

/**
 * Fixes the page's colours to its own theme, as the build does: it settles a token's `light-dark()`
 * where the token is declared, on the page's root. The dev server that this suite drives leaves it
 * to the browser, which settles it by the terminal's theme and would hide the fault.
 */
const asBuilt = (page: Page) =>
  page.evaluate(`(() => {
    const root = document.documentElement;
    const probe = root.appendChild(document.createElement("i"));
    for (const { selectorText, style } of [...document.styleSheets].flatMap((s) => [...s.cssRules])) {
      if (selectorText !== ":root") continue;
      for (const name of style) {
        if (!style.getPropertyValue(name).trim().startsWith("light-dark(")) continue;
        probe.style.color = "var(" + name + ")";
        root.style.setProperty(name, getComputedStyle(probe).color);
      }
    }
    probe.remove();
  })()`);

/** The contrast of the words of the button over the terminal with what is drawn behind them. */
const contrast = (page: Page) =>
  page.evaluate<number>(`(() => {
    const context = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
    // Read as drawn, as a style may give a colour in any notation.
    const pixel = (color) => {
      context.clearRect(0, 0, 1, 1);
      context.fillStyle = color;
      context.fillRect(0, 0, 1, 1);
      return [...context.getImageData(0, 0, 1, 1).data];
    };
    const luminance = (color) => {
      const [r, g, b] = pixel(color).map((byte) => {
        const c = byte / 255;
        return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const button = document.querySelector(".terminal-head .button");
    let behind = button;
    while (pixel(getComputedStyle(behind).backgroundColor)[3] === 0) behind = behind.parentElement;
    const words = luminance(getComputedStyle(button).color);
    const under = luminance(getComputedStyle(behind).backgroundColor);
    return (Math.max(words, under) + 0.05) / (Math.min(words, under) + 0.05);
  })()`);

for (const { app, terminal } of MIXES) {
  test(`a phone's Details button is readable over a ${terminal} terminal in a ${app} app`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await wearing(page, app);
    const id = await openShell(page, { cwd: workDir(), theme: terminal });
    await page.goto(appPage(`/shells/${id}`));
    const head = page.locator(`[data-terminal="${terminal}"] .terminal-head`);
    const details = head.getByRole("button", { name: "Details" });
    await expect(details).toBeVisible();
    await asBuilt(page);
    await expect.poll(() => contrast(page)).toBeGreaterThanOrEqual(4.5);
    await details.hover();
    await expect(details).toHaveAttribute("data-hovered", "true");
    await expect.poll(() => contrast(page)).toBeGreaterThanOrEqual(4.5);
  });

  test(`an agent's Shells button is readable over a ${terminal} terminal in a ${app} app, on, off and under a pointer`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await wearing(page, app);
    const body = { harness: "claude-code", cwd: workDir(), theme: terminal };
    const agentId = String(Reflect.get(await post(page, "/v1/agents", body), "agentId"));
    await page.goto(appPage(`/agents/${agentId}`));
    const head = page.locator(`[data-terminal="${terminal}"] .terminal-head`);
    const shells = head.getByRole("button", { name: /^Shells \d+$/ });
    await expect(shells).toBeVisible();
    await asBuilt(page);
    for (const on of [false, true]) {
      await page.mouse.move(0, 0);
      await expect(shells).toHaveAttribute("aria-pressed", String(!on));
      await expect.poll(() => contrast(page)).toBeGreaterThanOrEqual(4.5);
      await shells.click();
      await expect(shells).toHaveAttribute("aria-pressed", String(on));
      await expect(shells).toHaveAttribute("data-hovered", "true");
      await expect.poll(() => contrast(page)).toBeGreaterThanOrEqual(4.5);
    }
  });
}
