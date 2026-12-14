import type { Page } from "@playwright/test";
import { expect, test } from "./page.ts";

const SCHEMES = ["light", "dark"] as const;

/** The id of every story the gallery's sidebar links to. */
async function storyIds(page: Page): Promise<string[]> {
  await page.goto("/gallery.html");
  const links = page.getByRole("navigation", { name: "Stories" }).getByRole("link");
  const hrefs = await Promise.all((await links.all()).map((link) => link.getAttribute("href")));
  return hrefs.map((href) => new URLSearchParams(href ?? "").get("story") ?? "");
}

// The pages run in the browser, which has the DOM this package's types leave out, so what a
// frame reads is passed as a string.
const read = (page: Page, expression: string) => page.evaluate<unknown>(expression);

test("the gallery lists a story of every ui component and of the colour tokens", async ({
  page,
}) => {
  const ids = await storyIds(page);
  for (const title of [
    "button",
    "toggle-button",
    "toolbar",
    "tabs",
    "confirm-dialog",
    "live-status",
    "theme-switch",
    "icon",
    "colour-tokens",
  ]) {
    expect(
      ids.some((id) => id.startsWith(`${title}--`)),
      title,
    ).toBe(true);
  }
});

test("every story draws in light and in dark, with no error", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  for (const id of await storyIds(page)) {
    for (const scheme of SCHEMES) {
      await page.goto(`/gallery.html?frame=${id}&scheme=${scheme}`);
      await expect(page.locator("html"), `${id} in ${scheme}`).toHaveAttribute(
        "data-story",
        "ready",
      );
      await expect(page.getByRole("alert"), `${id} in ${scheme}`).toHaveCount(0);
    }
  }
  expect(errors).toEqual([]);
});

test("a story that isn't there is refused in words", async ({ page }) => {
  await page.goto("/gallery.html?frame=no-such--story&scheme=light");
  await expect(page.getByRole("alert")).toHaveText("No story no-such--story.");
  await expect(page.locator("html")).toHaveAttribute("data-story", "failed");
});

test("the index draws the chosen story in a light pane and a dark one, each to its contents", async ({
  page,
}) => {
  await page.goto("/gallery.html?story=colour-tokens--semantic");
  const swatches = [];
  for (const scheme of SCHEMES) {
    const pane = page.getByRole("region", { name: `Colour tokens, Semantic, ${scheme}` });
    await expect(pane.getByRole("table", { name: `${scheme} colours` })).toBeVisible();
    await expect(pane.getByRole("link", { name: "Open alone" })).toHaveAttribute(
      "href",
      `?frame=colour-tokens--semantic&scheme=${scheme}`,
    );
    // The swatch resolves --color-bg itself, so it shows the scheme reaching inside the pane.
    const swatch = pane.getByRole("row").filter({ hasText: "--color-bg" }).locator("span");
    swatches.push(await swatch.evaluate("(el) => getComputedStyle(el).backgroundColor"));
  }
  expect(swatches[0]).toEqual(expect.any(String));
  expect(swatches[0]).not.toBe(swatches[1]);
});

test("coarse input draws the coarse pointer's tokens under a mouse", async ({ page }) => {
  const hitMin = "(el) => getComputedStyle(el).getPropertyValue('--size-hit-min')";
  await page.goto("/gallery.html?frame=button--variants&scheme=light");
  const fine = await page.locator("html").evaluate(hitMin);
  await page.goto("/gallery.html?frame=button--variants&scheme=light&input=coarse");
  expect(await page.locator("html").evaluate(hitMin)).not.toBe(fine);

  await page.goto("/gallery.html?story=button--variants");
  await page.getByRole("button", { name: "Coarse input" }).click();
  await expect(page).toHaveURL(/input=coarse/);
  for (const scheme of SCHEMES) {
    const pane = page.getByRole("region", { name: `Button, Variants, ${scheme}` });
    expect(await pane.evaluate(hitMin)).not.toBe(fine);
  }
});

test("the theme switch's story leaves the frame's scheme and the device's theme alone", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=theme-switch--choice&scheme=light");
  await page.getByRole("radio", { name: "Dark" }).click();
  await expect(page.getByRole("radio", { name: "Dark" })).toBeChecked();
  expect(await read(page, "document.documentElement.dataset.theme")).toBe("light");
  expect(await read(page, "localStorage.getItem('bazhen.theme')")).toBeNull();
});
