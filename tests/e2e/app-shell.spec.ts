import type { Page } from "@playwright/test";
import {
  appPage,
  chooseColours,
  chooseTheme,
  expect,
  startAgent,
  test,
  uniqueName,
  withConfig,
  newContext,
} from "./page.ts";
import { launchProbe } from "./probe.ts";

test.afterEach(async () => {
  await chooseTheme("system");
  await chooseColours("bazhen");
});

/** Starts an agent and opens its page, which has Details; one that is but a message has none. */
async function openAgent(page: Page): Promise<void> {
  await page.goto(appPage(`/agents/${await startAgent(page, uniqueName("framed"))}`));
}

test("the new app's page draws the shell's frame: the rail, the centre and Details", async ({
  page,
}) => {
  await openAgent(page);
  await expect(page.getByRole("main")).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Rail" })).toHaveCount(1);
  await expect(page.getByRole("complementary", { name: "Details" })).toHaveCount(1);
});

test("a device's pinned theme is set before the app's script runs", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript({ content: `localStorage.setItem("bazhen.theme", "dark");` });
  // With the app's module never loading, only the page's head can have set it.
  await page.route("**/src/main.tsx", (route) => route.abort());
  await page.goto(appPage());
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(page.locator("#root")).toBeEmpty();
});

test("a long stored value that can't be used wraps inside its toast on a phone", async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await page.addInitScript({
    content: `localStorage.setItem("bazhen.fontSize", "W".repeat(500));`,
  });
  await page.goto(appPage());
  const toast = page.locator(".toasts .toast");
  await expect(toast).toContainText("bazhen.fontSize");
  expect(await toast.evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
});

test("the new app opens on Needs you, and its bar's link goes back there", async ({ page }) => {
  await page.goto(appPage());
  await expect(page).toHaveURL(/\/needs-you$/);
  await page.goto(`${appPage()}/settings`);
  await expect(page.getByRole("heading", { name: "Settings", exact: true })).toBeVisible();
  await page
    .getByRole("banner")
    .getByRole("link", { name: /Needs you/ })
    .click();
  await expect(page).toHaveURL(/\/needs-you$/);
});

test("a theme picked in Settings applies at once and outlives a reload", async ({ page }) => {
  await page.goto(appPage());
  await page.getByRole("link", { name: "Settings" }).click();
  // The page is dark before the daemon is asked, and a reload meanwhile would call the request off.
  const answered = page.waitForResponse((r) => r.url().endsWith("/v1/theme"));
  await page.getByRole("radiogroup", { name: "Theme" }).getByText("Dark").click();
  const html = page.locator("html");
  await expect(html).toHaveAttribute("data-theme", "dark");
  expect((await answered).ok()).toBe(true);
  await page.reload();
  await expect(html).toHaveAttribute("data-theme", "dark");
  await expect(page.getByRole("radio", { name: "Dark" }).first()).toBeChecked();
});

test("colors picked in Settings are drawn on every open page, and before a reload's first paint", async ({
  page,
  context,
}) => {
  await page.emulateMedia({ colorScheme: "dark" });
  const other = await context.newPage();
  await other.emulateMedia({ colorScheme: "light" });
  await other.goto(appPage());
  await page.goto(`${appPage()}/settings`);
  await page.getByRole("radiogroup", { name: "Colors" }).getByText("Gruvbox").click();
  // #1d2021, as the stylesheet spells it.
  const ground = "oklch(0.2408 0.0049 219.67)";
  await expect(page.locator("body")).toHaveCSS("background-color", ground);
  await expect(other.locator("html")).toHaveAttribute("data-colors", "gruvbox");
  await expect(other.locator("body")).not.toHaveCSS("background-color", ground);
  await expect(page.locator('meta[name="theme-color"]')).toHaveAttribute("content", ground);
  // What a field says while it is empty, which the browser draws in a grey of its own unless told.
  await other.goto(`${appPage()}/tasks`);
  const hint = await other
    .getByRole("searchbox", { name: "Search tasks and their pages" })
    .evaluate((field) => {
      const view = field.ownerDocument.defaultView;
      const drawn = view?.getComputedStyle(field, "::placeholder").color;
      field.style.color = "var(--color-text-muted)";
      return [drawn, view?.getComputedStyle(field).color];
    });
  expect(hint[0]).toBeDefined();
  expect(hint[0]).toBe(hint[1]);
  // With the app's module never loading, only the page's head can have set it.
  await page.route("**/src/main.tsx", (route) => route.abort());
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-colors", "gruvbox");
  await expect(page.locator("#root")).toBeEmpty();
});

test("a choice picked low in Settings doesn't scroll the app out of view", async ({ page }) => {
  // An Apple device's, which has the Option key to choose for, last of all.
  await page.addInitScript({
    content: `Object.defineProperty(navigator, "userAgent", { get: () => "Macintosh" });`,
  });
  // Short, so the choice is further down the page than the window is tall.
  await page.setViewportSize({ width: 1280, height: 400 });
  await page.goto(`${appPage()}/settings`);
  await page.getByRole("radiogroup", { name: "Option key" }).getByText("Sends Alt").click();
  await expect(page.getByRole("radio", { name: "Sends Alt" })).toBeFocused();
  expect(await page.locator(".bz-shell").evaluate((shell) => shell.scrollTop)).toBe(0);
});

test("Settings has no fleet beside it, has the way back before its heading at the edge, and goes back to the terminal", async ({
  page,
}) => {
  const { agentId } = await launchProbe(page);
  await page.goto(`${appPage()}/agents/${agentId}`);
  const rail = page.getByRole("navigation", { name: "Rail" });
  await expect(rail).toBeVisible();
  await page.getByRole("banner").getByRole("link", { name: "Settings" }).click();
  const heading = page.getByRole("heading", { name: "Settings", exact: true });
  await expect(heading).toBeVisible();
  await expect(rail).toHaveCount(0);
  const back = page.getByRole("link", { name: "Back", exact: true });
  for (const width of [1920, 820]) {
    await page.setViewportSize({ width, height: 900 });
    const [way, head] = [await back.boundingBox(), await heading.boundingBox()];
    expect(way?.x).toBeLessThanOrEqual(16);
    expect(head?.x).toBeGreaterThan((way?.x ?? 0) + (way?.width ?? 0));
    expect(head?.x).toBeLessThan(200);
  }
  // A reload keeps where they came from.
  await page.reload();
  await back.press("Enter");
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await expect(page.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
});

test("the new app says when no screen is at an address", async ({ page }) => {
  await page.goto(`${appPage()}/nowhere`);
  await expect(page.getByRole("main")).toContainText("Nothing is at this address.");
});

test("a move that takes the focused link with its screen puts focus on the next screen's pane", async ({
  page,
}) => {
  await page.goto(`${appPage()}/nowhere`);
  await page.getByRole("main").getByRole("link", { name: "Go to Needs you" }).press("Enter");
  await expect(page).toHaveURL(/\/needs-you$/);
  await expect(
    page.getByRole("main").getByRole("region", { name: "Open and closed needs" }),
  ).toBeFocused();
});

/** The path of the web app manifest Chrome read for the page, and what it finds wrong with it. */
async function appManifest(page: Page) {
  const cdp = await page.context().newCDPSession(page);
  const { url, errors } = await cdp.send("Page.getAppManifest");
  const { installabilityErrors } = await cdp.send("Page.getInstallabilityErrors");
  await cdp.detach();
  if (url === "") return null;
  return {
    path: new URL(url).pathname,
    errors: [...errors.map((e) => e.message), ...installabilityErrors.map((e) => e.errorId)],
  };
}

test("the new app offers itself as an app on a desktop that isn't a Mac", async ({ page }) => {
  await page.goto(appPage());
  await expect.poll(() => appManifest(page)).toEqual({ path: "/manifest.webmanifest", errors: [] });
});

test("the new app has no manifest on a Mac, so Add to Home Screen is as it was", async ({
  browser,
}) => {
  const page = await (await newContext(browser)).newPage();
  await page.addInitScript('Object.defineProperty(navigator, "platform", { value: "MacIntel" })');
  await page.goto(appPage());
  await expect(page.getByRole("main")).toBeVisible();
  expect(await appManifest(page)).toBeNull();
  await page.context().close();
});

/** The regions the app shows at each size class, by docs/app-architecture.md §7. */
const LAYOUTS = [
  { size: "compact", width: 390, height: 844, rail: 0, details: 0, tabs: 1 },
  { size: "medium", width: 700, height: 900, rail: 0, details: 0, tabs: 0 },
  { size: "expanded", width: 1000, height: 900, rail: 1, details: 0, tabs: 0 },
  { size: "large", width: 1280, height: 800, rail: 1, details: 1, tabs: 0 },
] as const;

/** Brings the rail into view at each size class. */
const RAIL_OPENERS = {
  compact: (page: Page) => page.getByRole("tab", { name: "Fleet" }).click(),
  medium: (page: Page) => page.getByRole("banner").getByRole("button", { name: "Fleet" }).click(),
  expanded: () => Promise.resolve(),
  large: () => Promise.resolve(),
};

for (const { size, width, height, ...shown } of LAYOUTS) {
  test(`the new app lays out its regions when ${size}, ${width}px wide, with no page scroll`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height });
    await openAgent(page);
    await expect(page.getByRole("main")).toBeVisible();
    await expect
      .poll(async () => ({
        rail: await page.getByRole("navigation", { name: "Rail" }).count(),
        details: await page.getByRole("complementary", { name: "Details" }).count(),
        tabs: await page.getByRole("tablist", { name: "Regions" }).count(),
        scroll: await page.evaluate<number[]>(`(() => {
          const doc = document.documentElement;
          return [doc.scrollHeight - doc.clientHeight, doc.scrollWidth - doc.clientWidth];
        })()`),
      }))
      .toEqual({ ...shown, scroll: [0, 0] });
  });
}

test("a phone has Tasks in its tabs, and Settings in Fleet beside the project, over the agents", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await startAgent(page, uniqueName("ways"));
  const rail = page.getByRole("navigation", { name: "Rail" });
  const shown = (name: string) => page.getByRole("main").getByRole("heading", { level: 1, name });
  await page.goto(appPage("/needs-you"));
  await page.getByRole("tab", { name: "Tasks" }).click();
  await expect(shown("Tasks")).toBeVisible();
  await page.getByRole("tab", { name: "Fleet" }).click();
  await expect(rail.getByRole("link", { name: /Needs you|Tasks/ })).toHaveCount(0);
  const project = await rail.getByRole("button", { name: /^Project: / }).boundingBox();
  const way = rail.getByRole("link", { name: "Settings", exact: true });
  expect(await way.boundingBox()).toMatchObject({ y: project?.y, width: 44, height: 44 });
  await way.click();
  await expect(shown("Settings")).toBeVisible();
});

test("a laptop window under 500px tall has every tab and the ways to the rest in view", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 450 });
  const agentId = await startAgent(page, uniqueName("low"));
  await page.goto(appPage(`/agents/${agentId}`));
  const list = page.getByRole("tablist", { name: "Regions" });
  const regions = list.getByRole("tab");
  await expect(regions).toHaveCount(5);
  const foot = await list.boundingBox();
  expect([foot?.width, (foot?.y ?? 0) + (foot?.height ?? 0)]).toEqual([1280, 450]);
  expect(foot?.height).toBeLessThanOrEqual(57);
  for (const tab of await regions.all()) await expect(tab).toBeInViewport({ ratio: 1 });
  const details = page.getByRole("tab", { name: "Details", exact: true });
  await expect(details).toBeInViewport({ ratio: 1 });
  await details.click();
  await expect(page.getByRole("complementary", { name: "Details" })).toBeInViewport({ ratio: 1 });
  await page.getByRole("tab", { name: "Fleet" }).click();
  const rail = page.getByRole("navigation", { name: "Rail" });
  await expect(rail.getByRole("link", { name: "Settings" })).toBeInViewport({ ratio: 1 });
  await regions.filter({ hasText: "Agent" }).click();
  // The agent comes back with the tab that was picked.
  await expect(details).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("complementary", { name: "Details" })).toBeInViewport({ ratio: 1 });
  await page
    .getByRole("tablist", { name: "The agent and its shells" })
    .getByRole("tab")
    .first()
    .click();
  await expect(page.locator(".terminal-well .xterm-screen")).toBeInViewport({ ratio: 1 });
});

test("a phone's agent line has no gap under its title, and opens from a tap anywhere on it", async ({
  browser,
  page,
}) => {
  const agentId = await startAgent(page, uniqueName("snug"));
  const context = await newContext(browser, {
    hasTouch: true,
    isMobile: true,
    viewport: { width: 390, height: 844 },
  });
  const phone = await context.newPage();
  await phone.goto(appPage("/needs-you"));
  await phone.getByRole("tab", { name: "Fleet" }).tap();
  const line = phone.locator(`[data-agent="${agentId}"]`);
  const top = async (part: string) => (await line.locator(part).boundingBox())?.y ?? NaN;
  await expect(line.locator(".agent-line-foot")).toBeVisible();
  expect((await top(".agent-line-foot")) - (await top(".agent-line-title"))).toBeLessThan(30);
  const height = (await line.boundingBox())?.height ?? 0;
  expect(height).toBeGreaterThanOrEqual(44);
  await line.tap({ position: { x: 40, y: height - 3 } });
  await expect(phone).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await context.close();
});

test("a compact window's Details fills the screen's place over the tabs, and scrolls inside itself", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(appPage(`/agents/${await startAgent(page, uniqueName("details"))}`));
  await page.getByRole("tab", { name: "Details", exact: true }).click();
  const details = page.getByRole("complementary", { name: "Details" });
  await expect(details).toBeVisible();
  await expect(page.locator(".terminal-host")).toHaveCount(0);
  // An agent's details are short, so the test makes them taller than the window.
  await page.evaluate(`(() => {
    const body = document.querySelector(".bz-shell-details-body");
    body.appendChild(document.createElement("div")).style.blockSize = "2000px";
  })()`);
  const drawn = await page.evaluate<{ below: number; scrolls: boolean; page: number }>(`(() => {
    const body = document.querySelector(".bz-shell-details-body");
    const doc = document.documentElement;
    return {
      below: Math.round(
        document.querySelector('[aria-label="Regions"]').getBoundingClientRect().top -
          body.getBoundingClientRect().bottom,
      ),
      scrolls: body.scrollHeight > body.clientHeight,
      page: doc.scrollHeight - doc.clientHeight,
    };
  })()`);
  expect(drawn).toEqual({ below: 0, scrolls: true, page: 0 });
});

test("a medium window's fleet drawer opens from the top bar at the window's edge", async ({
  page,
}) => {
  await page.setViewportSize({ width: 700, height: 900 });
  await page.goto(`${appPage()}/tasks`);
  await RAIL_OPENERS.medium(page);
  const drawer = page.getByRole("dialog", { name: "Fleet" });
  await expect(drawer.getByRole("navigation", { name: "Rail" })).toBeVisible();
  // At rest it is exactly there, so only a fraction of a pixel, from a scaled layout, is let through.
  await expect
    .poll(async () => {
      const opened = await drawer.boundingBox();
      return opened && { atEdge: Math.abs(opened.x) < 0.5, width: Math.round(opened.width) };
    })
    .toEqual({ atEdge: true, width: 344 });
});

test("the fleet's drawer opens again by touch once an agent was picked in it, over its terminal", async ({
  browser,
}) => {
  const context = await newContext(browser, {
    hasTouch: true,
    isMobile: true,
    viewport: { width: 820, height: 1180 },
  });
  const page = await context.newPage();
  const { agentId } = await launchProbe(page);
  await launchProbe(page);
  const fleet = page.getByRole("banner").getByRole("button", { name: "Fleet" });
  const drawer = page.getByRole("dialog", { name: "Fleet" });
  // Focus is given to it once it has slid in, so at its edge without focus it isn't open yet.
  const open = () =>
    expect
      .poll(() =>
        page.evaluate(`(() => {
          const sheet = document.querySelector(".sheet");
          return sheet !== null && Math.abs(sheet.getBoundingClientRect().left) < 0.5 &&
            sheet.contains(document.activeElement);
        })()`),
      )
      .toBe(true);
  await fleet.tap();
  await open();
  await drawer.locator(`[data-agent="${agentId}"]`).getByRole("button").first().tap();
  await expect(drawer).toHaveCount(0);
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await expect(page.locator(".docked-room-main").getByRole("textbox")).toBeFocused();
  // At once, while the page still waits for a touch keyboard to come.
  await fleet.tap();
  await open();
  await context.close();
});

for (const { size, width } of LAYOUTS.filter((layout) => layout.size !== "compact")) {
  test(`each panel's one button shows and hides it from the same place, with the terminal typed in keeping focus, when ${size}`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 900 });
    await openAgent(page);
    const terminal = page.locator(".docked-room-main").getByRole("textbox");
    await terminal.focus();
    for (const [name, of] of [
      [/^Shells \d+$/, "Shells for this agent"],
      [/^Details$/, "Details"],
    ] as const) {
      const button = page.getByRole("main").getByRole("button", { name });
      const panel = page.getByRole("complementary", { name: of });
      const at = await button.boundingBox();
      if ((await panel.count()) === 0) {
        await button.click();
        await expect(panel).toBeInViewport({ ratio: 1 });
      }
      await expect(button).toHaveAttribute("aria-pressed", "true");
      await button.click();
      await expect(panel).toHaveCount(0);
      await expect(button).toHaveAttribute("aria-pressed", "false");
      await expect(terminal).toBeFocused();
      expect(await button.boundingBox()).toEqual(at);
    }
  });
}

test("Details beside a terminal leave focus in it, and come next by Tab from their button", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1194, height: 834 });
  await openAgent(page);
  const terminal = page.locator(".docked-room-main").getByRole("textbox");
  const button = page.getByRole("button", { name: "Details", exact: true });
  const details = page.getByRole("complementary", { name: "Details" });
  await terminal.focus();
  await button.click();
  await expect(details).toBeVisible();
  await expect(terminal).toBeFocused();
  const line = await page.locator(".terminal-head").boundingBox();
  const panel = await details.boundingBox();
  expect([(panel?.x ?? 0) + (panel?.width ?? 0), panel?.y]).toEqual([
    1194,
    (line?.y ?? 0) + (line?.height ?? 0),
  ]);
  await button.focus();
  await page.keyboard.press("Tab");
  await expect(details.locator(":focus")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(terminal).toBeFocused();
  await expect(details).toBeVisible();
});

for (const { size, width, height } of [
  { size: "medium", width: 760, height: 1024 },
  { size: "expanded", width: 1100, height: 834 },
]) {
  test(`Details with no room beside a terminal when ${size} cover it, take focus, and close on Escape`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height });
    await openAgent(page);
    const terminal = page.locator(".docked-room-main").getByRole("textbox");
    const button = page.getByRole("button", { name: "Details", exact: true });
    const details = page.getByRole("complementary", { name: "Details" });
    await terminal.focus();
    await button.click();
    await expect(details).toBeFocused();
    await expect(terminal).toBeHidden();
    const line = await page.locator(".bz-shell-line").boundingBox();
    const panel = await details.boundingBox();
    expect([panel?.x, panel?.y, panel?.width]).toEqual([
      line?.x,
      (line?.y ?? 0) + (line?.height ?? 0),
      line?.width,
    ]);
    await expect(details.getByRole("button", { name: "Hide Details" })).toBeVisible();
    await expect(details.getByRole("button", { name: /size$/ })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(details).toHaveCount(0);
    await expect(terminal).toBeFocused();
  });
}

for (const { size, width, height } of LAYOUTS) {
  test(`a list taller than the rail scrolls inside it when ${size}, its links and buttons in view`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height });
    await page.goto(`${appPage()}/tasks`);
    const opener = RAIL_OPENERS[size];
    await opener(page);
    await expect(page.getByRole("navigation", { name: "Rail" })).toBeVisible();
    // No list fills the rail yet, so the test makes its place taller than the window.
    await page.evaluate(`(() => {
      const lists = document.querySelector(".bz-shell-fleet");
      lists.appendChild(document.createElement("div")).style.blockSize = "3000px";
    })()`);
    const drawn = await page.evaluate<Record<string, boolean>>(`(() => {
      const scrolls = (el) => el.scrollHeight > el.clientHeight;
      const rail = document.querySelector(".bz-shell-rail");
      const { top, bottom } = rail.lastElementChild.getBoundingClientRect();
      return {
        lists: scrolls(document.querySelector(".bz-shell-fleet")),
        rail: scrolls(rail),
        around: scrolls(rail.parentElement),
        last: bottom <= window.innerHeight && top >= 0,
      };
    })()`);
    expect(drawn).toEqual({ lists: true, rail: false, around: false, last: true });
  });
}

for (const { size, width, height } of LAYOUTS.filter((layout) => layout.size !== "compact")) {
  test(`the shells stand at the rail's foot and scroll past their most when ${size}`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height });
    await page.goto(`${appPage()}/tasks`);
    const opener = RAIL_OPENERS[size];
    await opener(page);
    const shells = page.getByRole("region", { name: "Shells" });
    const newShell = shells.getByRole("button", { name: "New shell" });
    await expect(newShell).toBeVisible();
    const measure = () =>
      page.evaluate<{ gap: number; share: number; scrolls: boolean }>(`(() => {
        const lists = document.querySelector(".bz-shell-fleet").getBoundingClientRect();
        const shells = document.querySelector(".shell-list").getBoundingClientRect();
        const body = document.querySelector(".shell-list-body");
        return {
          gap: Math.round(lists.bottom - shells.bottom),
          share: shells.height / lists.height,
          scrolls: body.scrollHeight > body.clientHeight,
        };
      })()`);
    const few = await measure();
    expect(few.gap).toBe(0);
    expect(few.share).toBeLessThan(0.4);
    await page.evaluate(`(() => {
      const body = document.querySelector(".shell-list-body");
      body.appendChild(document.createElement("div")).style.blockSize = "3000px";
    })()`);
    const many = await measure();
    expect(many).toMatchObject({ gap: 0, scrolls: true });
    expect(many.share).toBeCloseTo(0.4, 2);
    await expect(newShell).toBeInViewport({ ratio: 1 });
  });
}

test("the top bar holds all of its controls in a medium window at its narrowest", async ({
  page,
}) => {
  await page.setViewportSize({ width: 600, height: 900 });
  await page.goto(`${appPage()}/tasks`);
  const bar = page.getByRole("banner");
  await expect(bar.getByRole("button", { name: "Keys" })).toBeInViewport({ ratio: 1 });
  await expect(bar.getByRole("link", { name: "Settings" })).toBeInViewport({ ratio: 1 });
  await expect(bar.getByRole("button", { name: "Go to" })).toBeInViewport({ ratio: 1 });
  await expect(bar.getByRole("link", { name: "Tasks", exact: true })).toBeInViewport({ ratio: 1 });
  await expect(bar.getByRole("link", { name: /^Needs you/ })).toBeInViewport({ ratio: 1 });
});

test("the new app's keys hide its rail and open its shortcut list, off a Mac", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`${appPage()}/tasks`);
  const rail = page.getByRole("navigation", { name: "Rail" });
  await expect(rail).toBeVisible();
  await page.keyboard.press("Control+Shift+KeyB");
  await expect(rail).toHaveCount(0);
  await page.keyboard.press("Control+Shift+Slash");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
});

test("a key config.toml gives an action works, the default doesn't, and the list says so", async ({
  page,
}) => {
  await withConfig('[keys.app]\nneeds-you = "mod+j"\nzoom = "mod+z"\n', async () => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto(`${appPage()}/tasks`);
    await page.keyboard.press("Control+Shift+Slash");
    const list = page.getByRole("dialog", { name: "Keyboard shortcuts" });
    await expect(list).toContainText("Ctrl+Shift+J");
    await expect(list).not.toContainText("Ctrl+Shift+I");
    await expect(list).toContainText("keys.app.zoom: this app has no such action");
    await page.keyboard.press("Escape");
    await expect(list).toHaveCount(0);
    await page.keyboard.press("Control+Shift+KeyI");
    await expect(page).toHaveURL(/\/tasks$/);
    await page.keyboard.press("Control+Shift+KeyJ");
    await expect(page).toHaveURL(/\/needs-you$/);
  });
});

test("the new app's Go to opens on its key, does the action typed, and gives focus back", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(`${appPage()}/tasks`);
  await page.keyboard.press("Control+Shift+KeyK");
  const goTo = page.getByRole("dialog", { name: "Go to" });
  const field = goTo.getByRole("textbox", { name: "Go to" });
  await expect(field).toBeFocused();
  await field.pressSequentially("keyboard");
  await expect(goTo.getByRole("menuitem")).toHaveText([/Keyboard shortcuts/]);
  await page.keyboard.press("Enter");
  const list = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(list).toBeVisible();
  await expect(goTo).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(page.getByRole("banner").getByRole("button", { name: "Go to" })).toBeFocused();
});

test("the new app's Go to narrows to a scope by its prefix, and Backspace leaves it", async ({
  page,
}) => {
  await page.goto(`${appPage()}/tasks`);
  await page.getByRole("banner").getByRole("button", { name: "Go to" }).click();
  const goTo = page.getByRole("dialog", { name: "Go to" });
  const field = goTo.getByRole("textbox", { name: "Go to" });
  await field.pressSequentially(">");
  const chip = goTo.getByRole("button", { name: "Remove the Actions filter" });
  await expect(chip).toBeVisible();
  await expect(goTo.getByRole("menuitem").first()).toHaveText(/Needs you/);
  await field.press("Backspace");
  await expect(chip).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(goTo).toHaveCount(0);
});

/**
 * Presses `key`, then says the region focus is in, by its element, or `region` for the toasts',
 * and its name, or the page. React Aria forgets the region focus left in a later draw, and a key
 * back to that region before then moves nothing: a message sent now comes after that draw's own.
 */
async function pressIn(page: Page, key: string): Promise<string> {
  await page.keyboard.press(key);
  await page.evaluate(`new Promise((done) => {
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => done();
    port2.postMessage(null);
  })`);
  return page.evaluate<string>(`(() => {
    const region = document.activeElement?.closest("header, nav, main, aside, [role=region]");
    if (!region) return "page";
    const kind = region.matches("header, nav, main, aside") ? region.tagName.toLowerCase() : "region";
    return kind + ":" + (region.getAttribute("aria-label") ?? "");
  })()`);
}

test("Escape goes back to the terminal, from another screen and from the fleet's drawer too", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const { agentId } = await launchProbe(page);
  await page.goto(appPage(`/agents/${agentId}`));
  const terminal = page.getByRole("main").locator(".terminal-host .xterm-helper-textarea");
  await expect(terminal).toBeAttached();
  const rail = page.getByRole("navigation", { name: "Rail" });
  await rail.locator(`[data-agent="${agentId}"]`).getByRole("button").focus();
  await page.keyboard.press("Escape");
  await expect(terminal).toBeFocused();

  await page.keyboard.press("Control+Shift+O");
  await expect(page).toHaveURL(/\/tasks$/);
  await page.keyboard.press("Escape");
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await expect(terminal).toBeFocused();

  await page.setViewportSize({ width: 700, height: 900 });
  // The key hides the rail instead until the page has drawn itself at its new size.
  await expect(page.getByRole("navigation", { name: "Rail" })).toHaveCount(0);
  const drawer = page.getByRole("dialog", { name: "Fleet" });
  await page.keyboard.press("Control+Shift+B");
  await expect(drawer).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(drawer).toHaveCount(0);
  await expect(terminal).toBeFocused();
});

for (const { name, key, box } of [
  { name: "tasks", key: "Control+Shift+O", box: "Search tasks and their pages" },
  { name: "notebook", key: "Control+Shift+P", box: "Search everything written" },
]) {
  test(`the key of ${name} takes what is typed from a terminal to its search, and Escape clears it, then goes back`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    const { agentId } = await launchProbe(page);
    await page.goto(appPage(`/agents/${agentId}`));
    const terminal = page.getByRole("main").locator(".terminal-host .xterm-helper-textarea");
    await terminal.focus();
    const search = page.getByRole("searchbox", { name: box });
    await page.keyboard.press(key);
    await page.keyboard.type("larkspur");
    await expect(page).toHaveURL(new RegExp(`/${name}$`));
    await expect(search).toHaveValue("larkspur");
    // Pressed again, the key picks what is typed, for the next to take its place.
    await page.keyboard.press(key);
    await page.keyboard.type("wren");
    await expect(search).toHaveValue("wren");
    await page.keyboard.press("Escape");
    await expect(search).toHaveValue("");
    await expect(search).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
    await expect(terminal).toBeFocused();
  });
}

const DOCK = "Shells for this agent";
const dockDrawn = (page: Page) =>
  expect(page.getByRole("complementary", { name: DOCK })).toBeVisible();

test("F6 and Shift+F6 move focus between the new app's regions, round", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openAgent(page);
  await dockDrawn(page);
  await page.getByRole("navigation", { name: "Rail" }).focus();
  const seen = [
    await pressIn(page, "F6"),
    await pressIn(page, "F6"),
    await pressIn(page, "F6"),
    await pressIn(page, "F6"),
    await pressIn(page, "F6"),
    await pressIn(page, "Shift+F6"),
  ];
  expect(seen).toEqual([
    "main:",
    "aside:Details",
    `aside:${DOCK}`,
    "header:",
    "nav:Rail",
    "header:",
  ]);
});

test.describe("the new app's Details key, and F6 with a toast up", () => {
  test("the new app's key hides Details and shows it again, off a Mac", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await openAgent(page);
    const details = page.getByRole("complementary", { name: "Details" });
    await expect(details).toBeVisible();
    await page.keyboard.press("Control+Shift+Alt+KeyB");
    await expect(details).toHaveCount(0);
    await page.keyboard.press("Control+Shift+Alt+KeyB");
    await expect(details).toBeVisible();
  });

  test("F6 reaches the toasts' region while a toast shows, after the screen's, and Shift+F6 walks back", async ({
    page,
  }) => {
    // The daemon answers its health in another protocol, as after an upgrade: the shell says so in
    // a toast that stays.
    await page.route("**/v1/health", async (route) => {
      const response = await route.fetch();
      await route.fulfill({
        response,
        json: { ...(await response.json()), protocolId: "another" },
      });
    });
    await page.setViewportSize({ width: 1280, height: 800 });
    await openAgent(page);
    // By its class: what F6 reaches, and by what name, is the test's to say.
    await expect(page.locator(".toasts .toast")).toContainText(
      "This page and Bazhen are different builds.",
    );
    await dockDrawn(page);
    await page.getByRole("navigation", { name: "Rail" }).focus();
    const seen = [
      await pressIn(page, "F6"),
      await pressIn(page, "F6"),
      await pressIn(page, "F6"),
      await pressIn(page, "F6"),
      await pressIn(page, "F6"),
      await pressIn(page, "Shift+F6"),
      await pressIn(page, "Shift+F6"),
    ];
    expect(seen).toEqual([
      "main:",
      "aside:Details",
      `aside:${DOCK}`,
      "region:1 notification.",
      "header:",
      "region:1 notification.",
      `aside:${DOCK}`,
    ]);
  });
});
