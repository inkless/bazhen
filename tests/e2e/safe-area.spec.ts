import type { Browser, BrowserContextOptions, Page } from "@playwright/test";
import { appPage, expect, screen, startAgent, test, uniqueName } from "./page.ts";
import { drawnOutside, fillPanes, type Insets, setInsets } from "./safe-area.ts";
import { closeOpenedShells, input, openShell, shell, size } from "./shell-page.ts";
import { resizesSent, rowsToSpare, softKeyboard } from "./soft-keyboard.ts";
import { answerPatched } from "./support/state-route.ts";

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

test.afterEach(({ page }) => closeOpenedShells(page));

const newPage = async (browser: Browser, options: BrowserContextOptions, insets: Insets) => {
  // A sheet is then at its edge as it opens: on its way in, it has less to draw outside.
  const still = { ...options, reducedMotion: "reduce" } as const;
  const page = await (await browser.newContext(still)).newPage();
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

/** Whether a terminal's surface, its dock's and its tabs' too, is what is drawn at a point. */
const isTerminalAt = (page: Page, x: number, y: number) =>
  page.evaluate<boolean>(
    `document.elementFromPoint(${x}, ${y})?.closest("[data-terminal]") != null`,
  );

for (const { name, options, insets } of DEVICES.slice(0, 4)) {
  test(`a terminal's rows and keys keep clear of the screen's edges on ${name}, and its colours reach them`, async ({
    browser,
  }) => {
    const page = await newPage(browser, options, insets);
    const agentId = await startAgent(page, uniqueName("edges"));
    await shell(page);
    for (const at of ["shell", "agent"]) {
      if (at === "agent") {
        await page.goto(appPage(`/agents/${agentId}`));
        await expect.poll(() => screen(page), { timeout: 20_000 }).toContain("Claude Code");
        await input(page).focus();
      }
      // Typing drives it, so that its grid is this window's.
      await page.keyboard.type("x");
      await expect(size(page), at).toContainText("this window");
      await expect.poll(() => rowsToSpare(page), { message: at }).toBe(0);
      expect(await drawnOutside(page, insets), at).toEqual([]);
      const { width, height } = page.viewportSize() ?? { width: 0, height: 0 };
      expect(await isTerminalAt(page, width - 1, height / 2), at).toBe(true);
      expect(await isTerminalAt(page, width / 2, height - 1), at).toBe(true);
    }
    await page.context().close();
  });
}

test("the soft keyboard covers the home indicator, so the keys sit on it, and the notch stays clear", async ({
  browser,
}) => {
  const page = await newPage(browser, touch(390, 844), IPHONE);
  await softKeyboard(page);
  const sent = resizesSent(page);
  await shell(page);
  await page.keyboard.type("x");
  await expect(size(page)).toContainText("this window");
  await expect.poll(() => rowsToSpare(page)).toBe(0);
  const keys = page.getByRole("toolbar", { name: "Terminal keys" });
  const foot = async () => {
    const box = await keys.boundingBox();
    return Math.round((box?.y ?? 0) + (box?.height ?? 0));
  };
  const resizesFor = async (change: () => Promise<unknown>, keysEnd: number) => {
    const since = sent.length;
    await change();
    await expect.poll(foot).toBe(keysEnd);
    await expect.poll(() => sent.length).toBeGreaterThan(since);
    await expect.poll(() => rowsToSpare(page)).toBe(0);
    return sent.length - since;
  };
  expect(await foot()).toBe(844 - IPHONE.bottom);
  expect(await resizesFor(() => page.evaluate("bazhenKeyboard(340)"), 844 - 340)).toBe(1);
  expect(await drawnOutside(page, { ...IPHONE, bottom: 0 })).toEqual([]);
  const closing = async () => {
    await page.evaluate("document.activeElement.blur()");
    await page.evaluate("bazhenKeyboard(0)");
  };
  expect(await resizesFor(closing, 844 - IPHONE.bottom)).toBe(1);
  await page.context().close();
});

for (const { place, options, insets } of [
  { place: "under", options: touch(820, 1180), insets: IPAD },
  { place: "beside", options: touch(1024, 520), insets: IPHONE_ON_ITS_SIDE },
] as const) {
  test(`with a dock ${place} an agent's terminal, each keeps clear of only the edges it meets`, async ({
    browser,
  }) => {
    const page = await newPage(browser, options, insets);
    await page.addInitScript(`localStorage.setItem("bazhen.shells-dock", '{"hidden":false}')`);
    const agentId = await startAgent(page, uniqueName("docked"));
    await openShell(page, { linkedAgentId: agentId });
    await page.goto(appPage(`/agents/${agentId}`));
    await expect(page.locator(".terminal-well .xterm-screen")).toHaveCount(2);
    await expect.poll(() => drawnOutside(page, insets)).toEqual([]);
    /** The room each pane leaves around its terminal's rows and keys: right, bottom, left. */
    const spare = await page.evaluate<number[][]>(`[".docked-room-main", ".dock"].map((name) => {
      const pane = document.querySelector(name);
      const box = pane.getBoundingClientRect();
      const rows = [...pane.querySelectorAll(".terminal > *")]
        .map((row) => row.getBoundingClientRect()).filter((row) => row.height > 1);
      return [
        box.right - Math.max(...rows.map((row) => row.right)),
        box.bottom - Math.max(...rows.map((row) => row.bottom)),
        Math.min(...rows.map((row) => row.left)) - box.left - pane.clientLeft,
      ].map(Math.round);
    })`);
    const { right, bottom } = insets;
    expect(spare).toEqual(
      place === "under"
        ? [
            [0, 0, 0],
            [0, bottom, 0],
          ]
        : [
            [0, bottom, 0],
            [right, bottom, 0],
          ],
    );
    await page.context().close();
  });
}

/** Opens Go to and does the action it finds for `words`. */
async function goTo(page: Page, words: string) {
  await page.keyboard.press("Control+Shift+KeyK");
  await expect(page.getByRole("textbox", { name: "Go to" })).toBeFocused();
  await page.keyboard.type(words);
  await page.keyboard.press("Enter");
}

/** Each thing drawn over the page, opened from `/agents/a`. */
const OVERLAYS = {
  "Go to": async (page: Page) => {
    await page.keyboard.press("Control+Shift+KeyK");
    await expect(page.getByRole("dialog", { name: "Go to" })).toBeVisible();
  },
  "a dialog": async (page: Page) => {
    await goTo(page, "start an agent");
    await expect(page.getByRole("dialog", { name: "Start an agent" })).toBeVisible();
  },
  "a sheet": async (page: Page) => {
    await goTo(page, "keyboard shortcuts");
    await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  },
  "the page's keys": async (page: Page) => {
    await page.keyboard.press("g");
    await expect(page.locator(".page-keys")).toBeVisible();
  },
};

for (const { name, options, insets } of DEVICES.slice(0, 2)) {
  for (const [overlay, open] of Object.entries(OVERLAYS)) {
    test(`${overlay} keeps clear of the screen's edges on ${name}`, async ({ browser }) => {
      const page = await newPage(browser, options, insets);
      await page.goto(appPage("/agents/a"));
      await expect(page.getByRole("main")).toBeVisible();
      await open(page);
      expect(await drawnOutside(page, insets)).toEqual([]);
      await page.context().close();
    });
  }

  test(`a toast keeps clear of the screen's edges on ${name}`, async ({ browser }) => {
    const page = await newPage(browser, options, insets);
    // Another build's daemon: a toast that stays says so.
    await page.route("**/v1/health", (route) =>
      answerPatched(route, (health) => ({ ...health, protocolId: "another" })),
    );
    await page.goto(appPage("/needs-you"));
    await expect(page.locator(".toasts .toast")).toBeVisible();
    await expect.poll(() => drawnOutside(page, insets)).toEqual([]);
    await page.context().close();
  });

  test(`pairing keeps clear of the screen's edges on ${name}`, async ({ browser }) => {
    const unpaired = { ...options, storageState: { cookies: [], origins: [] } };
    const page = await newPage(browser, unpaired, insets);
    await page.goto(appPage("/needs-you"));
    await expect(page.getByRole("heading", { name: "Pair this browser" })).toBeVisible();
    expect(await drawnOutside(page, insets)).toEqual([]);
    await page.context().close();
  });
}

test("the fleet's drawer and Details' sheet keep clear of the screen's edges", async ({
  browser,
}) => {
  const insets = { top: 24, right: 40, bottom: 20, left: 40 };
  const page = await newPage(browser, touch(700, 900), insets);
  await page.goto(appPage("/agents/a"));
  const strip = page.getByRole("navigation", { name: "Agents" });
  await strip.getByRole("button", { name: "Fleet" }).click();
  const drawer = page.getByRole("dialog", { name: "Fleet" });
  await expect(page.getByRole("dialog", { name: "Fleet" })).toBeVisible();
  await fillPanes(page);
  expect(await drawnOutside(page, insets)).toEqual([]);
  // Beside the strip, not over it.
  await expect
    .poll(async () => {
      const [beside, opened] = await Promise.all([strip.boundingBox(), drawer.boundingBox()]);
      return Math.round((opened?.x ?? 0) - ((beside?.x ?? 0) + (beside?.width ?? 0)));
    })
    .toBe(0);
  await page.keyboard.press("Escape");
  await expect(drawer).toHaveCount(0);
  await page.keyboard.press("Control+Shift+Alt+KeyB");
  await expect(page.getByRole("dialog", { name: "Details" })).toBeVisible();
  await fillPanes(page);
  expect(await drawnOutside(page, insets)).toEqual([]);
  await page.context().close();
});
