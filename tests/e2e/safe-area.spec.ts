import type { Browser, BrowserContextOptions, Page } from "@playwright/test";
import { workDir } from "./env.ts";
import { appPage, expect, startAgent, test, uniqueName, newContext } from "./page.ts";
import { launchProbe } from "./probe.ts";
import { drawnOutside, fillPanes, gapsOf, type Insets, setInsets } from "./safe-area.ts";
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
const NO_INSETS = { top: 0, right: 0, bottom: 0, left: 0 };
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

const newPage = async (
  browser: Browser,
  options: BrowserContextOptions,
  insets: Insets,
  paired = true,
) => {
  // A sheet then goes to its edge in one step.
  const still = { ...options, reducedMotion: "reduce" } as const;
  const context = await (paired ? newContext(browser, still) : browser.newContext(still));
  const page = await context.newPage();
  await setInsets(page, insets);
  return page;
};

/**
 * Waits until the open sheet is at its edge. It is drawn a window's size off it first, for as long as
 * a touch keyboard may come, and counts as visible there, with nothing of it on the screen.
 */
const sheetAtEdge = (page: Page) =>
  expect
    .poll(() =>
      page.evaluate(`(() => {
        const sheet = document.querySelector(".sheet");
        if (sheet === null) return "no sheet";
        const { left, bottom } = sheet.getBoundingClientRect();
        const edge = sheet.dataset.position;
        return Math.abs(edge === "bottom" ? window.innerHeight - bottom : left) <= 1 ? "there" : edge;
      })()`),
    )
    .toBe("there");

/** The address of an agent just started: its page has Details, which one of no agent hasn't. */
const agentPath = async (page: Page) => `/agents/${await startAgent(page, uniqueName("edges"))}`;

/**
 * Opens the page at `path` and waits for what its centre shows. A page has none of it until it has
 * its pass and its first answers, and rows put into it before then would stand beside a terminal.
 */
async function goThere(page: Page, path: string) {
  await page.goto(appPage(path));
  const main = page.getByRole("main");
  await expect(main).toBeVisible();
  if (path !== "/needs-you") await expect(main.locator("[data-terminal]").first()).toBeVisible();
}

/** Every region of the page at `path` that the window can show, brought into view in turn. */
async function eachRegion(page: Page, path: string, look: (region: string) => Promise<void>) {
  await goThere(page, path);
  await look("the screen");
  const tab = page.getByRole("tab", { name: "Fleet" });
  if ((await tab.count()) > 0) {
    await tab.click();
    await expect(page.getByRole("navigation", { name: "Rail" })).toBeVisible();
    await look("the fleet");
    if ((await page.getByRole("tab", { name: /^(Agent|Shell)$/ }).count()) > 0) {
      await goThere(page, path);
      // A tab of an agent's, and a button on a shell's line.
      const details = page.getByRole("tab", { name: "Details", exact: true });
      await details.or(page.getByRole("button", { name: "Details", exact: true })).click();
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
    const shellId = await openShell(page, { cwd: workDir() });
    for (const path of ["/needs-you", await agentPath(page), `/shells/${shellId}`]) {
      await eachRegion(page, path, async (region) => {
        await fillPanes(page);
        expect(await drawnOutside(page, insets), `${path}, ${region}`).toEqual([]);
      });
    }
    await page.context().close();
  });
}

const NOTCHED = DEVICES[5];
const PADDED_ONCE = [
  { region: "the rail", at: ".bz-shell-rail", on: NOTCHED, edges: ["bottom", "left"] },
  { region: "Details", at: ".bz-shell-details", on: NOTCHED, edges: ["right", "bottom"] },
  {
    region: "the centre",
    at: ".bz-shell-centre",
    on: DEVICES[1],
    edges: ["right", "left"],
  },
  { region: "a sheet", at: ".sheet", on: DEVICES[1], edges: ["right", "bottom", "left"] },
] as const;

for (const { region, at, on, edges } of PADDED_ONCE) {
  test(`${region} is padded once by each edge of the screen it is at, not twice`, async ({
    browser,
  }) => {
    const page = await newPage(browser, on.options, NO_INSETS);
    await goThere(page, region === "the centre" ? "/needs-you" : await agentPath(page));
    if (region === "a sheet") {
      await goTo(page, "keyboard shortcuts");
      await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
      await sheetAtEdge(page);
    }
    await fillPanes(page);
    const without = await gapsOf(page, at);
    await setInsets(page, on.insets);
    const added = async () => {
      const gaps = await gapsOf(page, at);
      return edges.map((edge) => [edge, Math.round(gaps[edge] - without[edge])]);
    };
    await expect.poll(added).toEqual(edges.map((edge) => [edge, on.insets[edge]]));
    await page.context().close();
  });
}

/** Whether a terminal's surface, or the app's tabs, is drawn at a point. */
const isGroundAt = (page: Page, x: number, y: number) =>
  page.evaluate<boolean>(
    `document.elementFromPoint(${x}, ${y})
      ?.closest('[data-terminal], [role="tablist"][aria-label="Regions"]') != null`,
  );

for (const { name, options, insets } of [
  DEVICES[0],
  { ...DEVICES[0], name: "a phone with no home bar", insets: { ...IPHONE, top: 24, bottom: 0 } },
]) {
  test(`the app's tabs are each a finger's size, and apart from the terminal's keys, on ${name}`, async ({
    browser,
  }) => {
    const page = await newPage(browser, options, insets);
    await shell(page);
    const { width, height } = page.viewportSize() ?? { width: 0, height: 0 };
    const boxes = (selector: string) =>
      page.locator(selector).evaluateAll((all) =>
        all.map((one) => {
          const { x, y, right, bottom } = one.getBoundingClientRect();
          return { x, y, right, bottom };
        }),
      );
    const tabs = await boxes('[aria-label="Regions"] [role="tab"]');
    expect(tabs).toHaveLength(5);
    for (const { x, y, right, bottom } of tabs) {
      expect(Math.min(right - x, bottom - y)).toBeGreaterThanOrEqual(44);
      expect(x).toBeGreaterThanOrEqual(insets.left);
      expect(right).toBeLessThanOrEqual(width - insets.right);
      expect(bottom).toBeLessThanOrEqual(height - insets.bottom);
    }
    const [list] = await boxes('[aria-label="Regions"]');
    expect(height - (list?.y ?? 0) - insets.bottom).toBeLessThanOrEqual(56);
    const keys = await boxes('[aria-label="Terminal keys"] button');
    const gaps = keys
      .filter((key) => key.right > key.x)
      .flatMap((key) => tabs.map((tab) => tab.y - key.bottom));
    expect(Math.min(...gaps)).toBeGreaterThanOrEqual(10);
    await page.context().close();
  });
}

for (const { name, options, insets } of DEVICES.slice(0, 4)) {
  test(`a terminal's rows and keys keep clear of the screen's edges on ${name}, and its colours reach them`, async ({
    browser,
  }) => {
    const page = await newPage(browser, options, insets);
    for (const at of ["shell", "agent"]) {
      // Not Claude Code: a phone on its side has too few rows for all that it draws as it starts.
      await (at === "agent" ? launchProbe(page) : shell(page));
      await input(page).focus();
      // Typing drives it, so that its grid is this window's.
      await page.keyboard.type("x");
      await expect(size(page), at).toHaveAttribute("data-driving", "true");
      await expect.poll(() => rowsToSpare(page), { message: at }).toBe(0);
      expect(await drawnOutside(page, insets), at).toEqual([]);
      const { width, height } = page.viewportSize() ?? { width: 0, height: 0 };
      expect(await isGroundAt(page, width - 1, height / 2), at).toBe(true);
      expect(await isGroundAt(page, width / 2, height - 1), at).toBe(true);
    }
    await page.context().close();
  });
}

test("the soft keyboard covers the home indicator and hides the tabs, so the keys sit on it, and the notch stays clear", async ({
  browser,
}) => {
  const page = await newPage(browser, touch(390, 844), IPHONE);
  await softKeyboard(page);
  const sent = resizesSent(page);
  await shell(page);
  await page.keyboard.type("x");
  await expect(size(page)).toHaveAttribute("data-driving", "true");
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
  const tabs = page.getByRole("tablist", { name: "Regions" });
  const overTabs = Math.round((await tabs.boundingBox())?.y ?? 0);
  expect(await foot()).toBe(overTabs);
  expect(await resizesFor(() => page.evaluate("bazhenKeyboard(340)"), 844 - 340)).toBe(1);
  expect(await drawnOutside(page, { ...IPHONE, bottom: 0 })).toEqual([]);
  const closing = async () => {
    await page.evaluate("document.activeElement.blur()");
    await page.evaluate("bazhenKeyboard(0)");
  };
  expect(await resizesFor(closing, overTabs)).toBe(1);
  await page.context().close();
});

for (const { place, options, insets, kept } of [
  {
    place: "under",
    options: touch(820, 1180),
    insets: IPAD,
    kept: { shells: { isOpen: true } },
  },
  {
    place: "beside",
    options: touch(1300, 520),
    insets: IPHONE_ON_ITS_SIDE,
    kept: { right: "shells", shells: { place: "right", isOpen: true } },
  },
] as const) {
  test(`with a dock ${place} an agent's terminal, each keeps clear of only the edges it meets`, async ({
    browser,
  }) => {
    const page = await newPage(browser, options, insets);
    await page.addInitScript(
      `localStorage.setItem("bazhen.panels", ${JSON.stringify(JSON.stringify(kept))})`,
    );
    const agentId = await startAgent(page, uniqueName("docked"));
    await openShell(page, { linkedAgentId: agentId });
    await page.goto(appPage(`/agents/${agentId}`));
    await expect(page.locator(".terminal-well .xterm-screen")).toHaveCount(2);
    await expect.poll(() => drawnOutside(page, insets)).toEqual([]);
    /** The room each pane leaves right of its grid, under its last row, and left of its grid. */
    const spare = await page.evaluate<number[][]>(`[".docked-room-main", ".dock"].map((name) => {
      const pane = document.querySelector(name);
      const box = pane.getBoundingClientRect();
      const host = pane.querySelector(".terminal-host").getBoundingClientRect();
      const rows = [...pane.querySelectorAll(".terminal > *")]
        .map((row) => row.getBoundingClientRect()).filter((row) => row.height > 1);
      return [
        box.right - host.right,
        box.bottom - Math.max(...rows.map((row) => row.bottom)),
        host.left - box.left - pane.clientLeft,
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

test("the button that closes a docked shell, drawn while a key has it, keeps clear of a notch", async ({
  browser,
}) => {
  const page = await newPage(browser, NOTCHED.options, NOTCHED.insets);
  await page.addInitScript(`localStorage.setItem("bazhen.panels", '{"shells":{"isOpen":true}}')`);
  const agentId = await startAgent(page, uniqueName("closes"));
  await openShell(page, { linkedAgentId: agentId });
  await page.goto(appPage(`/agents/${agentId}`));
  const dock = page.getByRole("complementary", { name: "Shells for this agent" });
  await expect(dock.locator(".xterm-screen")).toBeVisible();
  // Without the rail, the dock is at the screen's left edge.
  await page.keyboard.press("Control+Shift+KeyB");
  await expect(page.getByRole("navigation", { name: "Rail" })).toHaveCount(0);
  const close = dock.locator(".tab-close-named").getByRole("button", { name: /^Close / });
  await close.focus();
  await expect(close).toBeInViewport({ ratio: 1 });
  await expect.poll(() => drawnOutside(page, NOTCHED.insets)).toEqual([]);
  const [row, button] = await Promise.all([dock.boundingBox(), close.boundingBox()]);
  expect(Math.round((button?.x ?? 0) - (row?.x ?? 0))).toBe(8 + NOTCHED.insets.left);
  await page.context().close();
});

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
    await sheetAtEdge(page);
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

  test(`a toast keeps clear of the screen's edges on ${name}, and no further in`, async ({
    browser,
  }) => {
    const page = await newPage(browser, options, insets);
    // Another build's daemon: a toast that stays says so.
    await page.route("**/v1/health", (route) =>
      answerPatched(route, (health) => ({ ...health, protocolId: "another" })),
    );
    await page.goto(appPage("/needs-you"));
    const toast = page.locator(".toasts .toast");
    await expect(toast).toBeVisible();
    await expect.poll(() => drawnOutside(page, insets)).toEqual([]);
    const { width, height } = page.viewportSize() ?? { width: 0, height: 0 };
    const box = await toast.boundingBox();
    const under = Math.round(height - (box?.y ?? 0) - (box?.height ?? 0));
    // Over the tabs, which clear the edge themselves.
    expect(under).toBe(64 + insets.bottom);
    const tabs = await page.getByRole("tablist", { name: "Regions" }).boundingBox();
    expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(tabs?.y ?? 0);
    if (width >= 600) {
      // From there it sits at the right, with a gap of its own of 20px.
      expect(Math.round(width - (box?.x ?? 0) - (box?.width ?? 0))).toBe(
        Math.max(20, insets.right),
      );
    }
    await page.context().close();
  });

  test(`pairing keeps clear of the screen's edges on ${name}`, async ({ browser }) => {
    const page = await newPage(browser, options, insets, false);
    await page.goto(appPage("/needs-you"));
    await expect(page.getByRole("heading", { name: "Pair this browser" })).toBeVisible();
    expect(await drawnOutside(page, insets)).toEqual([]);
    await page.context().close();
  });
}

test("the fleet's drawer, and Details in the terminal's place, keep clear of the screen's edges", async ({
  browser,
}) => {
  const insets = { top: 24, right: 40, bottom: 20, left: 40 };
  const page = await newPage(browser, touch(700, 900), insets);
  await goThere(page, await agentPath(page));
  await page.getByRole("banner").getByRole("button", { name: "Fleet" }).click();
  const drawer = page.getByRole("dialog", { name: "Fleet" });
  await expect(drawer).toBeVisible();
  await sheetAtEdge(page);
  await fillPanes(page);
  expect(await drawnOutside(page, insets)).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(drawer).toHaveCount(0);
  await page.keyboard.press("Control+Shift+Alt+KeyB");
  await expect(page.getByRole("complementary", { name: "Details" })).toBeVisible();
  await fillPanes(page);
  expect(await drawnOutside(page, insets)).toEqual([]);
  await page.context().close();
});
