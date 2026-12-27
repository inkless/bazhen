import type { Locator, Page } from "@playwright/test";
import { appPage, expect, post, startAgent, test } from "./page.ts";

// The controls over a terminal are readable with the app in the other theme, as it is on a device
// that isn't the one in use, whose theme terminals take.

const MIXES = [
  { app: "light", terminal: "dark" },
  { app: "dark", terminal: "light" },
] as const;

/** Opens an agent's page on a device in the theme `app`, while the one in use is in `terminal`. */
async function openMixed(
  page: Page,
  { app, terminal }: Record<"app" | "terminal", "light" | "dark">,
) {
  const agentId = await startAgent(page);
  await post(page, "/v1/theme/look", { look: terminal });
  // The other device stays the one in use, though this page is clicked.
  await page.route("**/v1/theme/look", (route) => route.fulfill({ json: { kept: [] } }));
  await page.emulateMedia({ colorScheme: app });
  await page.goto(appPage(`/agents/${agentId}`));
}

/**
 * A token of the page's as words over the terminal are drawn in it, then as the page's own are.
 * They are one colour in the build, which settles a token on the root: a dev server that left it
 * to the browser would settle it by the terminal's theme, and the contrast below would say nothing.
 */
const pageText = (strip: Locator) =>
  strip.evaluate((el) =>
    [el, el.ownerDocument.body].map((where) => {
      const probe = where.appendChild(el.ownerDocument.createElement("i"));
      probe.style.color = "var(--color-text)";
      const color = el.ownerDocument.defaultView?.getComputedStyle(probe).color;
      probe.remove();
      return color;
    }),
  );

/** The contrast of the words of the button over the terminal with what is drawn behind them. */
const contrast = (over: Locator) =>
  over.evaluate((button) => {
    const doc = button.ownerDocument;
    const context = doc.createElement("canvas").getContext("2d", { willReadFrequently: true });
    const view = doc.defaultView;
    if (!context || !view) throw new Error("no page to read colours in");
    // Read as drawn, as a style may give a colour in any notation.
    const pixel = (color: string) => {
      context.clearRect(0, 0, 1, 1);
      context.fillStyle = color;
      context.fillRect(0, 0, 1, 1);
      return [...context.getImageData(0, 0, 1, 1).data];
    };
    const luminance = (color: string) => {
      const [r = 0, g = 0, b = 0] = pixel(color).map((byte) => {
        const c = byte / 255;
        return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    let behind = button;
    while (pixel(view.getComputedStyle(behind).backgroundColor)[3] === 0) {
      if (!behind.parentElement) throw new Error("nothing is drawn behind the button");
      behind = behind.parentElement;
    }
    const words = luminance(view.getComputedStyle(button).color);
    const under = luminance(view.getComputedStyle(behind).backgroundColor);
    return (Math.max(words, under) + 0.05) / (Math.min(words, under) + 0.05);
  });

for (const { app, terminal } of MIXES) {
  test(`a phone's Details button is readable over a ${terminal} terminal in a ${app} app`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await openMixed(page, { app, terminal });
    // On a phone an agent's terminal has its tabs over it, and no line of its own.
    const strip = page.locator(`.agent-tabs[data-terminal="${terminal}"] > .tabs > .tab-bar`);
    const details = strip.getByRole("button", { name: "Details", exact: true });
    await expect(details).toBeVisible();
    const [over, own] = await pageText(strip);
    expect(over).toMatch(/\d/);
    expect(over).toBe(own);
    await expect.poll(() => contrast(details)).toBeGreaterThanOrEqual(4.5);
    await details.hover();
    await expect(details).toHaveAttribute("data-hovered", "true");
    await expect.poll(() => contrast(details)).toBeGreaterThanOrEqual(4.5);
  });

  test(`an agent's Shells button is readable over a ${terminal} terminal in a ${app} app, on, off and under a pointer`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await openMixed(page, { app, terminal });
    const head = page.locator(`[data-terminal="${terminal}"] .terminal-head`);
    const shells = head.getByRole("button", { name: /^Shells \d+$/ });
    await expect(shells).toBeVisible();
    const [over, own] = await pageText(head);
    expect(over).toMatch(/\d/);
    expect(over).toBe(own);
    for (const on of [false, true]) {
      await page.mouse.move(0, 0);
      await expect(shells).toHaveAttribute("aria-pressed", String(!on));
      await expect.poll(() => contrast(shells)).toBeGreaterThanOrEqual(4.5);
      await shells.click();
      await expect(shells).toHaveAttribute("aria-pressed", String(on));
      await expect(shells).toHaveAttribute("data-hovered", "true");
      await expect.poll(() => contrast(shells)).toBeGreaterThanOrEqual(4.5);
    }
  });
}
