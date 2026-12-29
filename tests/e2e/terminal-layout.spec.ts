import type { Browser, BrowserContextOptions, Locator, Page } from "@playwright/test";
import {
  appPage,
  expect,
  post,
  screen,
  startAgent,
  terminalGrid,
  test,
  twoFrames,
  uniqueName,
  newContext,
} from "./page.ts";
import { routeViews } from "./needs.ts";
import { launchProbe } from "./probe.ts";
import { closeOpenedShells, input, openShell, run, shell, size } from "./shell-page.ts";
import { resizesSent, rowsToSpare, softKeyboard } from "./soft-keyboard.ts";
import { startOn } from "./tasks.ts";

// The page is an app the size of the screen: the document never scrolls, and the terminal is in
// view without scrolling anything, on a phone, an iPad either way up and a desktop.

const phone = (width: number, height: number): BrowserContextOptions => ({
  hasTouch: true,
  isMobile: true,
  viewport: { width, height },
});

/**
 * An iPad and a desktop: the app's 56px bar, 40% over a terminal, and of the terminal's own parts
 * its head, 48px, its status, 31, its grid's edges, 16, and a row, 18, lost to rounding.
 */
const ROOMY = { above: 56, cap: 0.4, chrome: 113 };
/** A phone: one 48px line over a terminal, then its grid's edges and a row lost to rounding. */
const PHONE = { above: 48, cap: 0, chrome: 34 };

const SCREENS = [
  { name: "an iPhone upright", options: phone(390, 844), ...PHONE },
  { name: "an iPad upright", options: phone(820, 1180), ...ROOMY },
  { name: "an iPad on its side", options: phone(1180, 820), ...ROOMY },
  { name: "a desktop", options: { viewport: { width: 1280, height: 800 } }, ...ROOMY },
  {
    name: "a short, wide desktop",
    options: { viewport: { width: 1280, height: 560 } },
    ...ROOMY,
  },
  {
    name: "a laptop window under 500px tall",
    options: { viewport: { width: 1280, height: 450 } },
    ...PHONE,
  },
] as const;

/**
 * The least height of a terminal's screen by the rule in docs/standards/ui.md: of the `visible`
 * height, above the key bar, what is left under what the app has over the terminal (`above`) and
 * what the rule lets sit over it (`cap`), less the terminal's fixed parts (`chrome`).
 */
const least = (visible: number, { above, cap, chrome }: typeof ROOMY) =>
  (visible - above) * (1 - cap) - chrome;

const well = (page: Page) => page.locator(".terminal-well .xterm-screen");
const keyBar = (page: Page) => page.getByRole("toolbar", { name: "Terminal keys" });

test.afterEach(({ page }) => closeOpenedShells(page));

const newPage = async (browser: Browser, options: BrowserContextOptions) =>
  (await newContext(browser, options)).newPage();

/** How far the page reaches past the window, down and across: 0 when nothing can scroll it. */
const overflow = (page: Page) =>
  page.evaluate<{ down: number; across: number }>(`(() => {
    const doc = document.documentElement;
    return {
      down: Math.max(0, doc.scrollHeight - doc.clientHeight),
      across: Math.max(0, doc.scrollWidth - doc.clientWidth),
    };
  })()`);

/** The terminal's screen, and what shows of the window for it: all above the key bar and tabs. */
async function placed(page: Page) {
  const window = page.viewportSize() ?? { width: 0, height: 0 };
  const box = await well(page).boundingBox();
  const bar = (await keyBar(page).count()) === 0 ? null : await keyBar(page).boundingBox();
  const tabs = page.getByRole("tablist", { name: "Regions" });
  const foot = (await tabs.count()) === 0 ? null : await tabs.boundingBox();
  const bottom = Math.min(window.height, bar?.y ?? window.height, foot?.y ?? window.height);
  if (box === null) return { inView: false, height: 0, visible: bottom };
  return {
    inView:
      box.x >= 0 && box.y >= 0 && box.x + box.width <= window.width && box.y + box.height <= bottom,
    height: box.height,
    visible: bottom,
  };
}

for (const { name, options, ...rule } of SCREENS) {
  test(`an agent's terminal and a shell's fit ${name}, in view with no page scroll`, async ({
    browser,
  }) => {
    const page = await newPage(browser, options);
    for (const at of ["shell", "agent"]) {
      // Not Claude Code: a phone on its side has too few rows for all that it draws as it starts.
      await (at === "agent" ? launchProbe(page) : shell(page));
      await input(page).focus();
      // Typing drives it, so that its grid is this window's.
      await page.keyboard.type("x");
      await expect(size(page), at).toHaveAttribute("data-driving", "true");
      await expect
        .poll(async () => ({ page: await overflow(page), inView: (await placed(page)).inView }), {
          message: at,
        })
        .toEqual({ page: { down: 0, across: 0 }, inView: true });
      const { height, visible } = await placed(page);
      expect(height, at).toBeGreaterThanOrEqual(least(visible, rule));
    }
    await page.context().close();
  });
}

/** The words that float over a phone's terminal, and the line its cursor is on. */
const floated = (page: Page) =>
  page.evaluate<{ words: number[]; line: number[] }>(`(() => {
    const across = (box) => [Math.round(box.top), Math.round(box.bottom)];
    const words = document.querySelector(".terminal-size-driven").getBoundingClientRect();
    const input = document.querySelector(".xterm-helper-textarea");
    // On a touch screen it starts above the line, by its margin.
    const top = input.getBoundingClientRect().top - parseFloat(getComputedStyle(input).marginTop);
    return { words: across(words), line: [Math.round(top), Math.round(top) + 16] };
  })()`);

test("a phone says over its agent's terminal that another window drives it, clear of the cursor's line", async ({
  browser,
  page,
}) => {
  const agent = uniqueName("driven");
  const agentId = await startAgent(page, agent);
  const watching = await newPage(browser, phone(390, 844));
  const said = watching.locator(".terminal-size-driven");
  await watching.goto(appPage(`/agents/${agentId}`));
  await input(watching).focus();
  await watching.keyboard.type("x");
  await expect(size(watching)).toHaveAttribute("data-driving", "true");
  // The head takes no room, yet a screen reader still finds the page's heading in it.
  await expect(watching.getByRole("heading", { level: 1, name: agent })).toBeAttached();
  expect(await watching.locator(".terminal-head").boundingBox()).toMatchObject({
    width: 1,
    height: 1,
  });
  await expect(said).toHaveCount(0);

  await page.goto(appPage(`/agents/${agentId}`));
  await input(page).focus();
  await page.keyboard.type("y");
  await expect(size(page)).toHaveAttribute("data-driving", "true");
  await expect(said).toBeVisible();
  await expect(said).toHaveText(/^Driven from [^·]+$/);
  await expect(said).toBeInViewport({ ratio: 1 });
  await expect
    .poll(async () => {
      const { words, line } = await floated(watching);
      return Number(words[1]) <= Number(line[0]) || Number(words[0]) >= Number(line[1]);
    })
    .toBe(true);
  await watching.getByRole("tab", { name: "Details", exact: true }).tap();
  await expect(watching.getByRole("term").filter({ hasText: "Started as" })).toBeInViewport();
  await watching.getByRole("tab", { name: agent }).tap();
  await expect(input(watching)).toBeFocused();
  await watching.context().close();
});

test("the words over a phone's terminal leave its top while the cursor's line is there", async ({
  browser,
  page,
}) => {
  const id = await shell(page);
  await run(page, "clear");
  const watching = await newPage(browser, phone(390, 844));
  await watching.goto(appPage(`/shells/${id}`));
  const words = watching.locator(".terminal-size-driven");
  await expect(words).toBeInViewport({ ratio: 1 });
  const isLow = async () => {
    const [box, room] = await Promise.all([
      words.boundingBox(),
      watching.locator(".terminal-well").boundingBox(),
    ]);
    return (box?.y ?? 0) > (room?.y ?? 0) + (room?.height ?? 0) / 2;
  };
  await expect.poll(isLow).toBe(true);
  await run(page, "seq 200");
  await expect.poll(isLow).toBe(false);
  await watching.context().close();
});

test("a phone's line keeps Details and the picked tab in view with many shells, and the rest pan", async ({
  browser,
}) => {
  const page = await newPage(browser, phone(320, 640));
  const agentId = await startAgent(page, uniqueName("many"));
  for (let n = 0; n < 4; n += 1) await openShell(page, { linkedAgentId: agentId });
  await page.goto(appPage(`/agents/${agentId}`));
  const tabs = page.getByRole("tablist", { name: "The agent and its shells" }).getByRole("tab");
  // The agent, what it changed, its four shells, and its Details.
  await expect(tabs).toHaveCount(7);
  const inView = async (picked: Locator) => {
    await expect(picked).toHaveAttribute("aria-selected", "true");
    await expect(picked).toBeInViewport({ ratio: 0.99 });
    await expect(page.getByRole("button", { name: "New shell here" })).toBeInViewport({ ratio: 1 });
    await expect(page.getByRole("tab", { name: "Details", exact: true })).toBeInViewport({
      ratio: 1,
    });
  };
  await tabs.nth(5).tap();
  await inView(tabs.nth(5));
  await tabs.last().tap();
  await inView(tabs.last());
  // The agent's own, from the far end of the row that pans.
  await page.keyboard.press("Home");
  await inView(tabs.first());
  expect(await overflow(page)).toEqual({ down: 0, across: 0 });
  await page.context().close();
});

test("an agent's terminal and the shell docked with it are each wholly in view in a short, wide window", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 560 });
  const agentId = await startAgent(page, uniqueName("short"));
  await openShell(page, { linkedAgentId: agentId });
  await page.goto(appPage(`/agents/${agentId}`));
  const dock = page.getByRole("complementary", { name: "Shells for this agent" });
  const terminals = [page.locator(".docked-room-main"), dock];
  for (const terminal of terminals) {
    // Typing drives it, so that its grid is the room it has here.
    await terminal.getByRole("textbox", { name: "Terminal input" }).focus();
    await expect(terminal.locator(".xterm-screen")).toBeVisible();
    await page.keyboard.type("x");
    await expect(terminal.locator(".terminal-size")).toHaveAttribute("data-driving", "true");
  }
  // Of what its panes leave showing of it, not only of the window.
  for (const terminal of terminals) {
    await expect(terminal.locator(".xterm-screen")).toBeInViewport({ ratio: 1 });
  }
  const scrolls = page
    .locator(".agent-room, .dock")
    .evaluateAll((panes) => panes.map((pane) => pane.scrollHeight - pane.clientHeight));
  expect(await scrolls).toEqual([0, 0]);
  expect(await overflow(page)).toEqual({ down: 0, across: 0 });
});

/** Opens an agent's page with a shell docked with it and the dock shown, whatever the window. */
async function docked(browser: Browser, options: BrowserContextOptions) {
  const page = await newPage(browser, options);
  await softKeyboard(page);
  await page.addInitScript(`localStorage.setItem("bazhen.panels", '{"shells":{"isOpen":true}}')`);
  const agentId = await startAgent(page, uniqueName("docked"));
  const shellId = await openShell(page, { linkedAgentId: agentId });
  await page.goto(appPage(`/agents/${agentId}`));
  await expect(well(page).first()).toBeVisible();
  const main = page.locator(".docked-room-main");
  const dock = page.getByRole("complementary", { name: "Shells for this agent" });
  /** Types into the terminal in `pane`, so that its grid is the room it has here. */
  const drive = async (pane: Locator) => {
    await pane.getByRole("textbox", { name: "Terminal input" }).focus();
    await page.keyboard.type("x");
    await expect(pane.locator(".terminal-size")).toHaveAttribute("data-driving", "true");
  };
  return { page, shellId, main, dock, drive };
}

/**
 * What of the terminals drawn isn't wholly in view: each part of one that its pane or the window
 * cuts off, each well under the least height, 6rem, and each pane that scrolls.
 */
const outOfView = (page: Page) =>
  page.evaluate<string[]>(`(() => {
    const drawn = (e) => e.getBoundingClientRect().height > 1;
    const all = (selector) => [...document.querySelectorAll(selector)].filter(drawn);
    const cut = all(".terminal > *, .terminal .xterm-screen").filter((part) => {
      const box = part.getBoundingClientRect();
      const pane = part.closest(".docked-room-main, .dock, .agent-tabs").getBoundingClientRect();
      return box.top < pane.top - 0.5 || box.bottom > pane.bottom + 0.5 ||
        box.left < pane.left - 0.5 || box.right > pane.right + 0.5 ||
        box.bottom > visualViewport.height + 0.5 || box.right > innerWidth + 0.5;
    });
    const low = all(".terminal-well").filter((well) => well.offsetHeight < 96);
    const scrolls = all(".agent-room, .docked-room-main, .dock")
      .filter((pane) => pane.scrollHeight > pane.clientHeight);
    const named = (what, list) => list.map((e) => what + " " + e.className);
    return [...named("cut", cut), ...named("low", low), ...named("scrolls", scrolls)];
  })()`);

/** Whether the dock sits wholly to the right of the agent's terminal. */
async function beside(main: Locator, dock: Locator): Promise<boolean> {
  const [left, right] = await Promise.all([main.boundingBox(), dock.boundingBox()]);
  return left !== null && right !== null && right.x >= left.x + left.width - 0.5;
}

for (const [device, options] of [
  ["a wide desktop", { viewport: { width: 1900, height: 900 } }],
  ["a desktop", { viewport: { width: 1280, height: 900 } }],
  ["a tablet", phone(1180, 900)],
  ["a tablet whose fleet leaves the room narrow", phone(860, 900)],
] as const) {
  test(`the least heights a room is fitted by are those drawn on ${device}, with larger text too`, async ({
    browser,
  }) => {
    const { page } = await docked(browser, options);
    await expect(well(page)).toHaveCount(2);
    for (const px of [16, 24]) {
      const [read, drawn] = await page.evaluate<[number[], number[]]>(`(() => {
        document.documentElement.style.fontSize = "${px}px";
        const room = document.querySelector(".agent-room");
        const style = getComputedStyle(room);
        const least = (pane) => {
          const all = room.querySelector(pane);
          return all.offsetHeight - all.querySelector(".terminal-well").offsetHeight + 6 * ${px};
        };
        return [
          ["--agent-least", "--dock-least"].map((name) => parseFloat(style.getPropertyValue(name))),
          [".docked-room-main", ".dock"].map(least),
        ];
      })()`);
      expect(read, `${px}px text`).toEqual(drawn);
    }
    await page.context().close();
  });
}

test("Shells with no height under their agent's terminal are put away, and cover it when asked for, until there is", async ({
  browser,
}) => {
  const { page, main, dock, drive } = await docked(browser, phone(1024, 510));
  const button = page.getByRole("button", { name: "Shells 1" });
  await drive(main);
  await expect(dock).toHaveCount(0);
  await expect(button).toHaveAttribute("aria-pressed", "false");
  await expect.poll(() => outOfView(page)).toEqual([]);

  await button.tap();
  await expect(dock.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  await expect(main).toBeHidden();
  await drive(dock);
  await expect.poll(() => outOfView(page)).toEqual([]);
  // There is one size for them here, and no other place.
  await expect(dock.getByRole("button", { name: /size$|^Move/ })).toHaveCount(0);

  await page.setViewportSize({ width: 1024, height: 900 });
  await expect(main).toBeVisible();
  await expect(dock.getByRole("button", { name: "Full size" })).toBeVisible();
  await expect
    .poll(async () => [await outOfView(page), await beside(main, dock)])
    .toEqual([[], false]);
  await page.setViewportSize({ width: 1024, height: 510 });
  await expect(dock).toHaveCount(0);
  await expect(main).toBeVisible();
  await page.context().close();
});

test("a shell over its agent's terminal goes on taking what is typed as the window becomes compact, and back", async ({
  browser,
}) => {
  const { page, shellId, dock } = await docked(browser, phone(860, 510));
  await page.getByRole("button", { name: "Shells 1" }).tap();
  await expect(dock.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  await page.keyboard.type("yz");
  await expect.poll(() => screen(page, shellId)).toContain("yz");

  await page.setViewportSize({ width: 590, height: 900 });
  // The agent, what it changed, its shell, and its Details.
  await expect(
    page.getByRole("tablist", { name: "The agent and its shells" }).getByRole("tab"),
  ).toHaveCount(4);
  await expect(well(page)).toHaveCount(1);
  await expect(input(page)).toBeFocused();
  await page.keyboard.type("vw");
  await expect.poll(() => screen(page, shellId)).toContain("yzvw");

  await page.setViewportSize({ width: 860, height: 900 });
  await expect(dock.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  await expect.poll(() => outOfView(page)).toEqual([]);
  await page.context().close();
});

test("the soft keyboard leaves a wide tablet the terminal typed in, and both with Shells at the right", async ({
  browser,
}) => {
  const { page, main, dock, drive } = await docked(browser, phone(1180, 820));
  await drive(main);
  await drive(dock);
  const close = async () => {
    await page.evaluate("document.activeElement.blur()");
    await page.evaluate("bazhenKeyboard(0)");
  };
  await page.evaluate("bazhenKeyboard(400)");
  await expect(main).toBeHidden();
  await expect.poll(() => outOfView(page)).toEqual([]);
  await expect(dock.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  await close();
  await expect(main).toBeVisible();

  await dock.getByRole("button", { name: "Move to the right" }).tap();
  await expect(dock.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  await page.evaluate("bazhenKeyboard(400)");
  await expect
    .poll(async () => [await outOfView(page), await beside(main, dock)])
    .toEqual([[], true]);
  await expect(main).toBeVisible();
  await expect(dock.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
  await page.context().close();
});

test("the soft keyboard leaves a narrow room the terminal typed in, and the other comes back", async ({
  browser,
}) => {
  const { page, main, dock, drive } = await docked(browser, phone(860, 900));
  await drive(main);
  for (const [typed, other] of [
    [dock, main],
    [main, dock],
  ] as const) {
    await drive(typed);
    await page.evaluate("bazhenKeyboard(420)");
    await expect(other).toBeHidden();
    await expect.poll(() => outOfView(page)).toEqual([]);
    await expect(typed.getByRole("textbox", { name: "Terminal input" })).toBeFocused();
    await page.evaluate("document.activeElement.blur()");
    await page.evaluate("bazhenKeyboard(0)");
    await expect(other).toBeVisible();
    await expect.poll(() => outOfView(page)).toEqual([]);
  }
  await page.context().close();
});

/** Each element showing `text` that ends past the window's right edge, which clips it unseen. */
const pastRightEdge = (page: Page, text: string) =>
  page.evaluate<string[]>(`[...document.querySelectorAll("body *")].flatMap((e) => {
    const text = ${JSON.stringify(text)};
    if (![...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.includes(text))) return [];
    const box = e.getBoundingClientRect();
    return box.width > 0 && box.right > innerWidth + 0.5 ? [e.tagName + " " + box.right] : [];
  })`);

test("a 40-character name fits a phone, on the agent's page, in the fleet and on its task", async ({
  browser,
}) => {
  const page = await newPage(browser, phone(390, 844));
  // Nowhere to break it: 31 letters, `-`, and the eight of a base-36 time.
  const name = uniqueName("n".repeat(31));
  expect(name).toHaveLength(40);
  const task = { title: "Long names", brief: "Fit a phone." };
  const taskId = String(Reflect.get(await post(page, "/v1/tasks", task), "taskId"));
  const agentId = await startOn(page, taskId, name);
  const fits = async (where: string) => {
    await expect(page.getByText(name).filter({ visible: true }).first(), where).toBeVisible();
    await expect
      .poll(async () => ({ page: await overflow(page), cut: await pastRightEdge(page, name) }), {
        message: where,
      })
      .toEqual({ page: { down: 0, across: 0 }, cut: [] });
  };
  // Later files expect no open task, whatever happens here.
  try {
    await page.goto(appPage(`/agents/${agentId}`));
    await fits("the agent's page");
    await page.getByRole("tab", { name: "Fleet" }).click();
    await fits("the fleet");
    await page.goto(appPage("/tasks"));
    await fits("the tasks");
  } finally {
    await post(page, `/v1/tasks/${taskId}/finish`, { outcome: "cancelled" });
  }
  await page.context().close();
});

test("a terminal is resized once for the soft keyboard, to above it, on a phone", async ({
  browser,
}) => {
  const page = await newPage(browser, phone(390, 844));
  await softKeyboard(page);
  const sent = resizesSent(page);
  const id = await shell(page);
  // Nothing for iOS to offer to fill, correct or capitalise in what the terminal types through.
  for (const [attribute, value] of [
    ["autocomplete", "off"],
    ["autocapitalize", "none"],
    ["autocorrect", "off"],
    ["spellcheck", "false"],
  ] as const) {
    await expect(input(page)).toHaveAttribute(attribute, value);
  }
  // The dot is in the output alone, so the command as typed can't pass for it.
  await run(page, "clear; seq -f %g. 1 200");
  await expect.poll(() => screen(page, id)).toMatch(/^200\.\s*$/m);
  await expect(size(page)).toHaveAttribute("data-driving", "true");
  const { height } = page.viewportSize() ?? { height: 0 };
  const covered = Math.round(height * 0.4);
  const fleet = page.getByRole("tab", { name: "Fleet" });
  /** How many resizes `change` sends, until the tabs are shown or not and the grid fills its room. */
  const resizesFor = async (change: () => Promise<unknown>, tabs: boolean) => {
    const since = sent.length;
    await change();
    await expect.poll(() => sent.length).toBeGreaterThan(since);
    await expect(fleet).toBeVisible({ visible: tabs });
    await expect.poll(() => rowsToSpare(page)).toBe(0);
    return sent.length - since;
  };
  expect(await resizesFor(() => page.evaluate(`bazhenKeyboard(${covered})`), false)).toBe(1);
  const bar = await keyBar(page).boundingBox();
  expect(Math.round((bar?.y ?? 0) + (bar?.height ?? height))).toBeLessThanOrEqual(height - covered);
  // The last row, which the prompt is on, shows above the key bar.
  expect((await placed(page)).inView).toBe(true);
  expect(await overflow(page)).toEqual({ down: 0, across: 0 });

  // As iOS closes it: the terminal loses focus first, then the keyboard animates away.
  const closing = async () => {
    await page.evaluate("document.activeElement.blur()");
    await page.evaluate("bazhenKeyboard(0)");
  };
  expect(await resizesFor(closing, true)).toBe(1);
  await page.context().close();
});

test("the soft keyboard leaves a phone's agent only its terminal and keys: no tabs, and no status row", async ({
  browser,
}) => {
  const page = await newPage(browser, phone(390, 844));
  await softKeyboard(page);
  const agentId = await startAgent(page, uniqueName("typing"));
  await page.goto(appPage(`/agents/${agentId}`));
  const strip = page.locator(".agent-tabs .tab-bar");
  const regions = page.getByRole("tablist", { name: "Regions" });
  await expect(strip).toBeVisible();
  await input(page).focus();
  await page.evaluate("bazhenKeyboard(340)");
  await expect(strip).toBeHidden();
  await expect(regions).toBeHidden();
  await expect(page.getByText("Following new output")).toBeHidden();
  await expect(keyBar(page)).toBeVisible();
  await page.evaluate("document.activeElement.blur()");
  await page.evaluate("bazhenKeyboard(0)");
  await expect(strip).toBeVisible();
  await expect(regions).toBeVisible();
  await page.context().close();
});

test("a narrow phone's key bar shows the keys that answer a prompt beside Copy text, which the soft keyboard's own button replaces", async ({
  browser,
}) => {
  const page = await newPage(browser, phone(360, 740));
  await softKeyboard(page);
  await shell(page);
  const key = (name: string) => keyBar(page).getByRole("button", { name, exact: true });
  for (const name of ["Esc", "Tab", "Ctrl", "Up arrow", "Down arrow", "Enter", "Copy text"]) {
    await expect(key(name), name).toBeInViewport({ ratio: 1 });
  }
  await expect(key("Close keyboard")).toBeHidden();
  await page.evaluate("bazhenKeyboard(340)");
  for (const name of ["Esc", "Tab", "Ctrl", "Up arrow", "Down arrow", "Enter", "Close keyboard"]) {
    await expect(key(name), name).toBeInViewport({ ratio: 1 });
  }
  // It is the last of the keys that scroll.
  await expect(key("Copy text")).not.toBeInViewport();
  await key("Copy text").scrollIntoViewIfNeeded();
  await expect(key("Copy text")).toBeInViewport({ ratio: 1 });
  await page.context().close();
});

test("a drag over what can't scroll doesn't move the page, but a pinch is the browser's", async ({
  browser,
}) => {
  const page = await newPage(browser, phone(390, 844));
  await shell(page);
  /** Drags the key bar by `dy` with `fingers`; answers whether the page kept it from moving it. */
  const prevented = (dy: number, fingers: number) =>
    page.evaluate<boolean>(`(() => {
      const el = document.querySelector(".key-bar");
      const box = el.getBoundingClientRect();
      const touches = (dy) =>
        Array.from({ length: ${fingers} }, (_, i) => new Touch({
          identifier: i,
          target: el,
          clientX: box.x + box.width / 2 + i * 40,
          clientY: box.y + box.height / 2 + dy,
        }));
      const init = (dy) => ({ bubbles: true, cancelable: true, touches: touches(dy) });
      el.dispatchEvent(new TouchEvent("touchstart", init(0)));
      const move = new TouchEvent("touchmove", init(${dy}));
      el.dispatchEvent(move);
      el.dispatchEvent(new TouchEvent("touchend", { bubbles: true, cancelable: true }));
      return move.defaultPrevented;
    })()`);
  expect([await prevented(-40, 1), await prevented(-3, 1), await prevented(-40, 2)]).toEqual([
    true,
    true,
    false,
  ]);
  await page.context().close();
});

test("a terminal is drawn at its room's size until the daemon answers, and asks it for none", async ({
  page,
}) => {
  const id = await shell(page);
  const said: string[] = [];
  // Its socket opens, and nothing ever answers it.
  await page.routeWebSocket(/\/v1\/terminals\/[^/]+\/stream/, (ws) => {
    ws.onMessage((message) => {
      if (typeof message === "string") {
        said.push(String(Reflect.get(Object(JSON.parse(message)), "type")));
      }
    });
  });
  await page.goto(appPage(`/shells/${id}`));
  await expect(well(page)).toBeVisible();
  await expect.poll(async () => (await placed(page)).inView).toBe(true);
  const before = await terminalGrid(page, id);
  await page.setViewportSize({ width: 1280, height: 580 });
  await expect.poll(() => terminalGrid(page, id)).not.toBe(before);
  expect((await placed(page)).inView).toBe(true);
  // It asks for no size. A ping says nothing of one: the page sends it to learn whether anyone answers.
  expect(said.filter((type) => type !== "ping")).toEqual(["hello"]);
});

test("a terminal keeps the daemon's grid through a resize before its view attaches", async ({
  page,
}) => {
  const id = await shell(page);
  const told: string[] = [];
  // All that the daemon says is held back once it has said the terminal's size.
  await page.routeWebSocket(/\/v1\/terminals\/[^/]+\/stream/, (ws) => {
    const server = ws.connectToServer();
    let holding = false;
    server.onMessage((message) => {
      if (holding) return;
      ws.send(message);
      const frame: unknown = typeof message === "string" ? JSON.parse(message) : null;
      if (Reflect.get(Object(frame), "type") !== "geometry") return;
      told.push(`${Reflect.get(Object(frame), "cols")}x${Reflect.get(Object(frame), "rows")}`);
      holding = true;
    });
  });
  await page.goto(appPage(`/shells/${id}`));
  await expect.poll(() => told.length).toBeGreaterThan(0);
  await expect.poll(() => terminalGrid(page, id)).toBe(told.at(-1));
  const host = page.locator(".terminal-host");
  const height = await host.evaluate((element) => element.clientHeight);
  await page.setViewportSize({ width: 1280, height: 520 });
  await expect.poll(() => host.evaluate((element) => element.clientHeight)).not.toBe(height);
  await twoFrames(page);
  expect(await terminalGrid(page, id)).toBe(told.at(-1));
});

test("a phone keeps focus on the page as its fleet gives way to the agent opened from it", async ({
  browser,
}) => {
  const page = await newPage(browser, phone(390, 844));
  const agentId = await startAgent(page, uniqueName("focus"));
  await page.goto(appPage("/needs-you"));
  await page.getByRole("tab", { name: "Fleet" }).tap();
  await page.locator(`[data-agent="${agentId}"]`).getByRole("button").tap();
  await expect(page).toHaveURL(new RegExp(`/agents/${agentId}$`));
  await expect(well(page)).toBeVisible();
  await expect
    .poll(() => page.evaluate<boolean>("document.activeElement?.closest('main') != null"))
    .toBe(true);
  await page.context().close();
});

test("a phone draws an agent's link as its page before the daemon answers, so no tab moves under a tap", async ({
  browser,
}) => {
  const page = await newPage(browser, phone(390, 844));
  const agentId = await startAgent(page, uniqueName("link"));
  const views = await routeViews(page);
  views.hold();
  await page.goto(appPage(`/agents/${agentId}`));
  const tabs = page.getByRole("tab");
  /** Where each tab is drawn, by its text. */
  const boxes = async () => {
    const drawn = await Promise.all(
      (await tabs.all()).map(
        async (tab) => [String(await tab.textContent()), await tab.boundingBox()] as const,
      ),
    );
    return Object.fromEntries(drawn);
  };
  await expect(page.getByText("Loading the agent")).toBeVisible();
  const held = await boxes();
  expect(Object.keys(held)).toHaveLength(await tabs.count());
  expect(Object.keys(held)).toContain("Fleet");
  views.release();
  await expect(well(page)).toBeVisible();
  // The agent's own tabs are drawn below by now; those there before stay put, each at its size.
  await expect(page.getByRole("tablist", { name: "The agent and its shells" })).toBeVisible();
  expect(await boxes()).toMatchObject(held);
  await page.context().close();
});
