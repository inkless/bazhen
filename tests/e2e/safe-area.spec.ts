import type { Browser, BrowserContextOptions, Page } from "@playwright/test";
import { appPage, expect, test } from "./page.ts";
import { drawnOutside, fillPanes, type Insets, setInsets } from "./safe-area.ts";

// The page is drawn under a phone's notch, a tablet's corners and the home indicator, so it keeps
// what it says and its controls clear of them, while its colours reach the screen's edge.

const touch = (width: number, height: number): BrowserContextOptions => ({
  hasTouch: true,
  isMobile: true,
  viewport: { width, height },
});

const IPHONE = { top: 59, right: 0, bottom: 34, left: 0 };
const IPHONE_ON_ITS_SIDE = { top: 0, right: 59, bottom: 21, left: 59 };
const IPAD = { top: 24, right: 0, bottom: 20, left: 0 };

const DEVICES = [
  { name: "an iPhone upright", options: touch(390, 844), insets: IPHONE },
  { name: "an iPhone on its side", options: touch(844, 390), insets: IPHONE_ON_ITS_SIDE },
  { name: "an iPad upright", options: touch(820, 1180), insets: IPAD },
  { name: "an iPad on its side", options: touch(1180, 820), insets: IPAD },
  { name: "a large iPad on its side", options: touch(1366, 1024), insets: IPAD },
  // No such device: a large window's regions meet the sides too, which only this shows.
  {
    name: "a large screen with a notch either side",
    options: touch(1366, 1024),
    insets: { top: 24, right: 59, bottom: 20, left: 59 },
  },
] as const;

const newPage = async (browser: Browser, options: BrowserContextOptions, insets: Insets) => {
  const page = await (await browser.newContext(options)).newPage();
  await setInsets(page, insets);
  return page;
};

/** Every region of the page at `path` that the window can show, brought into view in turn. */
async function eachRegion(page: Page, path: string, look: (region: string) => Promise<void>) {
  await page.goto(appPage(path));
  await expect(page.getByRole("main")).toBeVisible();
  await look("the screen");
  const tab = page.getByRole("tab", { name: "Fleet" });
  if ((await tab.count()) > 0) {
    await tab.click();
    await expect(page.getByRole("navigation", { name: "Rail" })).toBeVisible();
    await look("the fleet");
    if ((await page.getByRole("tab").count()) > 2) {
      await page.getByRole("tab").nth(2).click();
      await page.getByRole("tab", { name: "Details" }).click();
      await expect(page.getByRole("complementary", { name: "Details" })).toBeVisible();
      await look("Details");
    }
  }
}

for (const { name, options, insets } of DEVICES) {
  test(`the frame's words and controls keep clear of the screen's edges on ${name}`, async ({
    browser,
  }) => {
    const page = await newPage(browser, options, insets);
    for (const path of ["/needs-you", "/agents/a"]) {
      await eachRegion(page, path, async (region) => {
        await fillPanes(page);
        expect(await drawnOutside(page, insets), `${path}, ${region}`).toEqual([]);
      });
    }
    await page.context().close();
  });
}
