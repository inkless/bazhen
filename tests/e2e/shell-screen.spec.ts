import type { Browser, Page } from "@playwright/test";
import {
  appPage,
  atBottom,
  chooseTheme,
  expect,
  foregrounds,
  onAlternateScreen,
  screen,
  terminalCursor,
  terminalFontFamily,
  terminalFontSize,
  terminalGrid,
  test,
  twoFrames,
  viewportTop,
  withConfig,
  get,
  newContext,
} from "./page.ts";
import {
  closeLater,
  closeOpenedShells,
  input,
  probe,
  PROMPT,
  run,
  shell,
  size,
  toCell,
} from "./shell-page.ts";
import { routeStreams } from "./streams.ts";

// The web app's terminal end to end, on a shell's page: the page, the daemon and a holder. Most
// tests run the key probe in the shell, which logs exactly the bytes a program receives.

/** The device every test's browser is paired as. */
const DRIVEN = /^Driven from e2e · \d+×\d+$/;

const hex = (text: string) => Buffer.from(text, "latin1").toString("hex");
const well = (page: Page) => page.locator(".terminal-well");

test.afterEach(({ page }) => closeOpenedShells(page));

/** The page's hellos, asks for the lease and input, on the terminal streams it opens from now on. */
function watchSent(page: Page) {
  const frames: string[] = [];
  page.on("websocket", (ws) => {
    if (!ws.url().includes("/v1/terminals/")) return;
    ws.on("framesent", ({ payload }) => {
      frames.push(typeof payload === "string" ? payload : "<input>");
    });
  });
  return () =>
    frames
      .map((frame) =>
        frame === "<input>" ? frame : String(Reflect.get(Object(JSON.parse(frame)), "type")),
      )
      .filter((type) => ["hello", "engage", "<input>"].includes(type));
}

/** Opens the shell in a second tab, which watches. */
async function secondView(page: Page, id: string, text: string): Promise<Page> {
  const second = await page.context().newPage();
  await second.goto(appPage(`/shells/${id}`));
  await expect.poll(() => screen(second, id), { timeout: 15_000 }).toContain(text);
  await expect(second.locator(".terminal-head-driven")).toHaveText(DRIVEN);
  return second;
}

/**
 * Gives a view that watches a larger window, and waits until the other view's grid is on its ground
 * in the middle: a cell's place read before that is on the ground by the time it is pressed.
 */
async function widen(watching: Page) {
  await watching.setViewportSize({ width: 1600, height: 1000 });
  await onItsGround(watching);
}

const onItsGround = async (watching: Page) => {
  await expect(watching.locator(".terminal-host")).toHaveAttribute("data-apart");
  await twoFrames(watching);
};

/** A place on the ground over the grid of another view, at the grid's middle. */
async function overTheGrid(page: Page): Promise<[number, number]> {
  const ground = await page.locator(".terminal-host").boundingBox();
  const grid = await page.locator(".terminal-host > .xterm").boundingBox();
  if (ground === null || grid === null) throw new Error("no terminal is drawn");
  expect(grid.y - ground.y, "ground over the grid").toBeGreaterThan(20);
  return [grid.x + grid.width / 2, (ground.y + grid.y) / 2];
}

/** The numbers on the terminal's rows, scrollback included. */
const numbers = async (page: Page, id: string) =>
  (await screen(page, id))
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => /^\d+$/.test(line))
    .map(Number);

const upTo = (from: number, to: number) =>
  Array.from({ length: to - from + 1 }, (_, i) => from + i);

test("sends Enter, Shift+Enter and F6 from a shell's page to its program", async ({ page }) => {
  const program = await probe(page);
  const since = program.mark();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Shift+Enter");
  await page.keyboard.press("F6");
  await expect.poll(() => program.received(since)).toBe(hex("\r\x1b\r\x1b[17~"));
});

test("sends the text a device bound to a chord, and leaves one it unbound to the terminal", async ({
  page,
}) => {
  const keys = JSON.stringify({ "ctrl+enter": "bound", "shift+enter": null });
  await page.addInitScript({
    content: `localStorage.setItem("bazhen.keyMap", ${JSON.stringify(keys)});`,
  });
  const program = await probe(page);
  const since = program.mark();
  await page.keyboard.press("Control+Enter");
  await page.keyboard.press("Shift+Enter");
  await expect.poll(() => program.received(since)).toBe(hex("bound\r"));
});

test("sends what config.toml comes to bind, in a terminal already open", async ({ page }) => {
  const program = await probe(page);
  await withConfig('[keys.terminal]\n"ctrl+f9" = "from the file"\n', () =>
    expect(async () => {
      const since = program.mark();
      await page.keyboard.press("Control+F9");
      await expect
        .poll(() => program.received(since), { timeout: 1_000 })
        .toBe(hex("from the file"));
    }).toPass(),
  );
});

test("sends Esc and the letter for Option+letter on a Mac that asked for it", async ({ page }) => {
  await page.addInitScript({
    content: `Object.defineProperty(navigator, "platform", { value: "MacIntel" });
      localStorage.setItem("bazhen.optionIsMeta", "true");`,
  });
  const program = await probe(page);
  const since = program.mark();
  await page.keyboard.press("Alt+KeyB");
  await expect.poll(() => program.received(since)).toBe(hex("\x1bb"));
});

test("takes keys and a font saved in another tab's Settings, in a terminal already open", async ({
  page,
  context,
}) => {
  const program = await probe(page);
  const settings = await context.newPage();
  await settings.goto(`${appPage()}/settings`);
  for (const [label, text] of [
    ["Terminal keys", '{"ctrl+enter": "from Settings"}'],
    ["Terminal font", "serif"],
  ] as const) {
    const form = settings.locator("form").filter({ has: settings.getByLabel(label) });
    await form.getByLabel(label).fill(text);
    await form.getByRole("button", { name: "Save" }).click();
    await expect(form.getByRole("status")).toHaveText("Applied.");
  }
  await page.bringToFront();
  await expect.poll(() => terminalFontFamily(page)).toMatch(/^serif, "JetBrainsMono NFM", /);
  const since = program.mark();
  await page.keyboard.press("Control+Enter");
  await expect.poll(() => program.received(since)).toBe(hex("from Settings"));
});

test("draws an open terminal larger once Settings says so in another tab, at the grid that leaves", async ({
  page,
  context,
}) => {
  // Details step aside where the larger text leaves them no room, which would give it columns.
  await page.setViewportSize({ width: 1600, height: 900 });
  await shell(page);
  const grid = async () => {
    const [cols, rows] = String(await terminalGrid(page)).split("x");
    return { cols: Number(cols), rows: Number(rows) };
  };
  const before = await grid();
  expect(await terminalFontSize(page)).toBe(14);
  const settings = await context.newPage();
  await settings.goto(`${appPage()}/settings`);
  const text = settings.getByRole("group", { name: "Terminal text size" });
  for (const _ of [15, 16, 17, 18]) {
    await text.getByRole("button", { name: "Larger terminal text" }).click();
  }
  await expect(text.getByRole("status")).toHaveText("18 px");
  await page.bringToFront();
  await expect.poll(() => terminalFontSize(page)).toBe(18);
  await expect.poll(async () => (await grid()).cols).toBeLessThan(before.cols);
  expect((await grid()).rows).toBeLessThan(before.rows);
});

const pressNewShell = async (page: Page) => {
  await page
    .getByRole("navigation", { name: "Rail" })
    .getByRole("button", { name: "New shell" })
    .click();
  await expect(page).toHaveURL(/\/shells\/term_/);
  closeLater(new URL(page.url()).pathname.replace("/shells/", ""));
};

test.describe("the one theme", () => {
  test.afterEach(() => chooseTheme("system"));

  test("chosen in Settings draws another page and its open shell in it at once, and a new shell", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.emulateMedia({ colorScheme: "light" });
    await page.goto(appPage());
    await pressNewShell(page);
    const terminal = page.locator("section.terminal");
    await expect(terminal).toHaveAttribute("data-terminal", "light");
    const settings = await page.context().newPage();
    await settings.goto(appPage("/settings"));
    await settings.getByRole("radiogroup", { name: "Theme" }).getByText("Dark").click();
    await expect(terminal).toHaveAttribute("data-terminal", "dark");
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await expect(settings.locator(".settings-problem")).toHaveCount(0);
    const before = page.url();
    await pressNewShell(page);
    await expect(page).not.toHaveURL(before);
    await expect(terminal).toHaveAttribute("data-terminal", "dark");
  });

  test("left to the system has shells look as the page in use does", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.emulateMedia({ colorScheme: "light" });
    await page.goto(appPage());
    await pressNewShell(page);
    const terminal = page.locator("section.terminal");
    await expect(terminal).toHaveAttribute("data-terminal", "light");
    const other = await page.context().newPage();
    await other.emulateMedia({ colorScheme: "dark" });
    await other.goto(appPage("/settings"));
    await expect(terminal).toHaveAttribute("data-terminal", "dark");
    await expect(page.locator("html")).not.toHaveAttribute("data-theme", /./);
    await terminal.click();
    await expect(terminal).toHaveAttribute("data-terminal", "light");
    await page.emulateMedia({ colorScheme: "dark" });
    await expect(terminal).toHaveAttribute("data-terminal", "dark");
  });
});

test("the new app's keys work from a shell's terminal, and a chord the app doesn't bind reaches its program", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const program = await probe(page);
  const since = program.mark();
  await page.keyboard.press("Control+Shift+KeyB");
  await expect(page.getByRole("navigation", { name: "Rail" })).toHaveCount(0);
  await page.keyboard.press("Control+Shift+ArrowLeft");
  await expect.poll(() => program.received(since)).toBe(hex("\x1b[1;6D"));
});

/** Longer than a view waits, after focus or a click, before it takes a terminal over. */
const STILL_MS = 1_000;

test("looking at a shell another view drives leaves it driving; a click in it takes it over at this window's size, and neither view takes it back", async ({
  page,
}) => {
  const asked = watchSent(page);
  const program = await probe(page);
  const watching = await page.context().newPage();
  await watching.setViewportSize({ width: 1000, height: 560 });
  const sent = watchSent(watching);
  await watching.goto(appPage(`/shells/${program.id}`));
  await expect.poll(() => screen(watching, program.id)).toContain("key-probe ready");
  await expect(watching.locator(".terminal-head-driven")).toHaveText(DRIVEN);
  const grid = await terminalGrid(page, program.id);
  await watching.waitForTimeout(STILL_MS);
  expect(sent().filter((type) => type !== "hello")).toEqual([]);

  const since = program.mark();
  const before = asked().length;
  await well(watching).locator(".xterm-screen").click();
  await expect(size(watching)).toHaveAttribute("data-driving", "true");
  await expect(page.locator(".terminal-head-driven")).toHaveText(DRIVEN);
  await expect.poll(() => terminalGrid(page, program.id)).not.toBe(grid);
  const taken = await terminalGrid(watching, program.id);
  await watching.waitForTimeout(STILL_MS);
  expect(await terminalGrid(page, program.id)).toBe(taken);
  expect(asked().slice(before)).toEqual([]);
  expect(sent().filter((type) => type === "engage")).toHaveLength(1);
  // The program asked for focus reports, and is told of this view's once.
  expect(program.received(since)).toBe(hex("\x1b[I"));
  await watching.keyboard.press("y");
  await expect.poll(() => program.received(since)).toBe(hex("\x1b[Iy"));
});

test("the first key typed in a shell another view drives takes it over at once, and once", async ({
  page,
}) => {
  const program = await probe(page);
  const watching = await page.context().newPage();
  const sent = watchSent(watching);
  await watching.goto(appPage(`/shells/${program.id}`));
  await expect(watching.locator(".terminal-head-driven")).toHaveText(DRIVEN);
  const since = program.mark();
  await input(watching).focus();
  await watching.keyboard.press("x");
  await expect(size(watching)).toHaveAttribute("data-driving", "true");
  await watching.keyboard.press("y");
  await watching.waitForTimeout(STILL_MS);
  expect(program.received(since)).toBe(hex("\x1b[Ixy"));
  expect(sent().filter((type) => type === "engage")).toHaveLength(1);
});

/** What a copy in the terminal gives: its selected text. */
const selectedText = (page: Page) =>
  page.evaluate(`(() => {
    const clipboardData = new DataTransfer();
    document.querySelector(".terminal .xterm-helper-textarea").dispatchEvent(
      new ClipboardEvent("copy", { clipboardData, bubbles: true, cancelable: true }),
    );
    return clipboardData.getData("text/plain");
  })()`);

test("text dragged over in a shell another view drives stays under the mouse and selected, and a click then takes the shell over", async ({
  page,
}) => {
  const id = await shell(page);
  await run(page, "echo two words");
  await expect.poll(() => screen(page, id)).toContain("\ntwo words");
  const watching = await secondView(page, id, "\ntwo words");
  await widen(watching);
  const grid = await terminalGrid(page, id);
  const row = (await screen(watching, id)).split("\n").findIndex((l) => l.startsWith("two words"));
  await toCell(watching, id, 0, row);
  await watching.mouse.down();
  await toCell(watching, id, 9, row);
  await watching.waitForTimeout(STILL_MS);
  expect(await terminalGrid(watching, id)).toBe(grid);
  await watching.mouse.up();
  await watching.waitForTimeout(STILL_MS);
  expect([await selectedText(watching), await terminalGrid(watching, id)]).toEqual([
    "two words",
    grid,
  ]);

  await watching.mouse.click(...(await middle(watching)));
  await expect(size(watching)).toHaveAttribute("data-driving", "true");
  await expect.poll(() => terminalGrid(watching, id)).not.toBe(grid);
});

test("a drag in a program with the mouse only takes over a shell of another size, once released, and the next click reaches the cell under it", async ({
  page,
}) => {
  const program = await probe(page, "--mouse");
  const { id } = program;
  const watching = await secondView(page, id, "key-probe ready");
  await widen(watching);
  const grid = await terminalGrid(page, id);
  const since = program.mark();
  await toCell(watching, id, 2, (await viewportTop(watching, id)) + 1);
  await watching.mouse.down();
  await toCell(watching, id, 9, (await viewportTop(watching, id)) + 1);
  await watching.waitForTimeout(STILL_MS);
  expect(await terminalGrid(watching, id)).toBe(grid);
  await watching.mouse.up();
  await expect(size(watching)).toHaveAttribute("data-driving", "true");
  await expect.poll(() => terminalGrid(watching, id)).not.toBe(grid);
  // Of the drag nothing, and of the take that focus is here.
  await expect.poll(() => program.received(since)).toBe(hex("\x1b[I"));

  await toCell(watching, id, 5, (await viewportTop(watching, id)) + 3);
  await watching.mouse.down();
  await watching.mouse.up();
  await expect.poll(() => program.received(since)).toBe(hex("\x1b[I\x1b[<0;6;4M\x1b[<0;6;4m"));
});

test("a click on the ground beside a shell another view drives takes it over, though text was selected, and the next key reaches its program", async ({
  page,
}) => {
  const program = await probe(page);
  const { id } = program;
  const watching = await secondView(page, id, "key-probe ready");
  await widen(watching);
  const grid = await terminalGrid(page, id);
  const row = (await screen(watching, id)).split("\n").findIndex((l) => l.startsWith("key-probe"));
  await toCell(watching, id, 0, row);
  await watching.mouse.down();
  await toCell(watching, id, 9, row);
  await watching.mouse.up();
  await expect.poll(() => selectedText(watching)).toBe("key-probe");
  const since = program.mark();
  await watching.mouse.click(...(await overTheGrid(watching)));
  await expect(input(watching)).toBeFocused();
  await expect(size(watching)).toHaveAttribute("data-driving", "true");
  await expect.poll(() => terminalGrid(watching, id)).not.toBe(grid);
  await watching.keyboard.press("y");
  await expect.poll(() => program.received(since)).toBe(hex("\x1b[Iy"));
});

/** The middle of the terminal, as much of it as shows. */
async function middle(page: Page): Promise<[number, number]> {
  const box = await well(page).boundingBox();
  return [(box?.x ?? 0) + (box?.width ?? 0) / 2, (box?.y ?? 0) + (box?.height ?? 0) / 2];
}

/** Hides the page or shows it, as a switch of tabs does: headless, every tab says it is visible. */
const background = (page: Page, hidden: boolean) =>
  page.evaluate(`
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "${hidden ? "hidden" : "visible"}",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  `);

/** Goes to a screen in the page as it is, keeping the terminals it holds. */
const goInPage = (page: Page, path: string) => page.locator(`a[href$="${path}"]`).first().click();

for (const { how, hide, show } of [
  {
    how: "swapped for another shell",
    hide: (page: Page, _id: string, other: string) => goInPage(page, `/shells/${other}`),
    show: (page: Page, id: string) => goInPage(page, `/shells/${id}`),
  },
  {
    how: "on a page in the background",
    hide: (page: Page) => background(page, true),
    show: (page: Page) => background(page, false),
  },
]) {
  test(`a shell's terminal ${how} gives up the lease and leaves the size alone until it is shown, when it takes its own with no key`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const other = await shell(page);
    const program = await probe(page);
    const watching = await secondView(page, program.id, "key-probe ready");
    const grid = await terminalGrid(watching, program.id);

    const driving = program.mark();
    await hide(page, program.id, other);
    await expect(watching.locator(".terminal-head-driven")).toHaveCount(0);
    await expect.poll(() => program.received(driving)).toBe(hex("\x1b[O"));
    await page.setViewportSize({ width: 1280, height: 700 });
    await page.waitForTimeout(STILL_MS);
    expect(await terminalGrid(watching, program.id)).toBe(grid);

    const since = program.mark();
    await show(page, program.id);
    await expect(size(page)).toHaveAttribute("data-driving", "true");
    await expect(watching.locator(".terminal-head-driven")).toHaveText(DRIVEN);
    await expect.poll(() => terminalGrid(watching, program.id)).not.toBe(grid);
    await page.keyboard.press("y");
    await expect.poll(() => program.received(since)).toBe(hex("\x1b[Iy"));
  });
}

/** Opens the shell on a phone, whose swipes stop where the finger lifts, and says what it sends. */
async function phoneView(browser: Browser, id: string) {
  const context = await newContext(browser, {
    hasTouch: true,
    isMobile: true,
    viewport: { width: 390, height: 844 },
    reducedMotion: "reduce",
  });
  const phone = await context.newPage();
  const sent = watchSent(phone);
  await phone.goto(appPage(`/shells/${id}`));
  const cdp = await context.newCDPSession(phone);
  /** Swipes over the middle of the terminal, or over another place. */
  const swipe = async (dx: number, dy: number, over?: [number, number]) => {
    const [x, y] = over ?? (await middle(phone));
    const at = (part: number) => ({ x: x + dx * part, y: y + dy * part });
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at(-0.5)] });
    await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [at(0.5)] });
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  return { phone, sent, swipe };
}

test("a phone copies a line its shell wrapped as one line, from output it saw and from a snapshot", async ({
  browser,
}) => {
  const context = await newContext(browser, {
    hasTouch: true,
    isMobile: true,
    viewport: { width: 390, height: 844 },
    permissions: ["clipboard-read", "clipboard-write"],
  });
  const phone = await context.newPage();
  const id = await shell(phone);
  await run(phone, "printf '%0150d\\n' 7");
  const copied = async () => {
    await expect.poll(() => screen(phone, id)).toMatch(/\n0+7\s*\n/);
    await phone.getByRole("button", { name: "Copy text" }).tap();
    const sheet = phone.getByRole("dialog", { name: "Terminal text" });
    const copyAll = sheet.getByRole("button", { name: "Copy all" });
    // At rest: a tap on a moving button can make Playwright scroll the sheet to where it closes.
    await expect(copyAll).toBeInViewport({ ratio: 1 });
    await copyAll.tap();
    await expect(sheet.getByRole("button", { name: "Copied" })).toBeVisible();
    const text = String(await phone.evaluate("navigator.clipboard.readText()"));
    return text.split("\n").filter((line) => /^0+7$/.test(line));
  };
  const line = `${"0".repeat(149)}7`;
  expect(await copied()).toEqual([line]);
  await phone.evaluate("navigator.clipboard.writeText('')");
  await phone.reload();
  expect(await copied()).toEqual([line]);
  await closeOpenedShells(phone);
  await context.close();
});

/** The edges of the terminal's grid that its well shows. */
const edgesInView = (page: Page) =>
  page.evaluate<string[]>(`(() => {
    const box = document.querySelector(".terminal-host").getBoundingClientRect();
    const grid = document.querySelector(".xterm-screen").getBoundingClientRect();
    return [
      grid.top >= box.top && "top",
      grid.left >= box.left && "left",
      grid.bottom <= box.bottom && "bottom",
      grid.right <= box.right && "right",
    ].filter(Boolean);
  })()`);

/** Swipes over all of a grid larger than the phone, which shows two of its edges at a time. */
async function swipeToEachCorner({
  phone,
  swipe,
}: Awaited<ReturnType<typeof phoneView>>): Promise<void> {
  const edgesAfter = (dx: number, dy: number) => async () => {
    await swipe(dx, dy);
    return edgesInView(phone);
  };
  await expect.poll(edgesAfter(-300, -300)).toEqual(["bottom", "right"]);
  await expect.poll(edgesAfter(300, 0)).toEqual(["left", "bottom"]);
  await expect.poll(edgesAfter(0, 300)).toEqual(["top", "left"]);
  await expect.poll(edgesAfter(-300, 0)).toEqual(["top", "right"]);
}

const DESKTOP = { width: 1400, height: 1200 };

test("a phone shows all of a shell a desktop drives, scaled and swiped over, and takes it to its own size with a tap", async ({
  page,
  browser,
}) => {
  await page.setViewportSize(DESKTOP);
  const program = await probe(page);
  const grid = await terminalGrid(page, program.id);
  const view = await phoneView(browser, program.id);
  const { phone, sent } = view;
  await expect.poll(() => screen(phone, program.id)).toContain("key-probe ready");
  await expect(phone.locator(".terminal-head-driven")).toHaveText(DRIVEN);
  await expect(size(phone)).toContainText("scaled");
  await swipeToEachCorner(view);
  await phone.waitForTimeout(STILL_MS);
  expect(sent()).toEqual(["hello"]);
  expect(await terminalGrid(phone, program.id)).toBe(grid);
  expect(await terminalGrid(page, program.id)).toBe(grid);

  await phone.touchscreen.tap(...(await middle(phone)));
  await expect(size(phone)).toHaveAttribute("data-driving", "true");
  await expect.poll(() => edgesInView(phone)).toEqual(["top", "left", "bottom", "right"]);
  expect(await terminalGrid(phone, program.id)).not.toBe(grid);
  await expect
    .poll(() => terminalGrid(page, program.id))
    .toBe(await terminalGrid(phone, program.id));
  await phone.context().close();
});

test("a phone's swipe on the ground beside a shell leaves it alone, and a tap there takes it and opens the keyboard, as one on the shell does", async ({
  page,
  browser,
}) => {
  await page.setViewportSize({ width: 1400, height: 500 });
  const program = await probe(page);
  const { phone, sent, swipe } = await phoneView(browser, program.id);
  await expect.poll(() => screen(phone, program.id)).toContain("key-probe ready");
  await onItsGround(phone);
  const ground = await overTheGrid(phone);
  await swipe(0, 60, ground);
  await swipe(-120, 0, ground);
  await phone.waitForTimeout(STILL_MS);
  expect(sent()).toEqual(["hello"]);
  await expect(input(phone)).not.toBeFocused();

  await phone.touchscreen.tap(...ground);
  await expect(input(phone)).toBeFocused();
  await expect(size(phone)).toHaveAttribute("data-driving", "true");
  expect(sent().filter((type) => type === "engage")).toHaveLength(1);
  await phone.context().close();
});

test("a shell last used on a phone is drawn at a desktop window's size once opened there, with no key", async ({
  page,
  browser,
}) => {
  const other = await shell(page);
  const id = await shell(page);
  await goInPage(page, `/shells/${other}`);
  const { phone } = await phoneView(browser, id);
  await expect.poll(() => screen(phone, id)).toMatch(PROMPT);
  await input(phone).focus();
  await expect(size(phone)).toHaveAttribute("data-driving", "true");
  await expect.poll(() => edgesInView(phone)).toEqual(["top", "left", "bottom", "right"]);
  const grid = await terminalGrid(phone, id);

  await goInPage(page, `/shells/${id}`);
  await expect(size(page)).toHaveAttribute("data-driving", "true");
  await expect.poll(() => terminalGrid(page, id)).not.toBe(grid);
  await expect(phone.locator(".terminal-head-driven")).toHaveText(DRIVEN);
  await phone.context().close();
});

test("a phone that opens a shell once the desktop that drove it has gone shows all of it at the desktop's size, until it types", async ({
  page,
  browser,
}) => {
  await page.setViewportSize(DESKTOP);
  const program = await probe(page);
  const grid = await terminalGrid(page, program.id);
  await page.goto("about:blank");
  const view = await phoneView(browser, program.id);
  const { phone, sent } = view;
  await expect.poll(() => screen(phone, program.id)).toContain("key-probe ready");
  await expect(size(phone)).toContainText("scaled");
  await expect(phone.locator(".terminal-head-driven")).toHaveCount(0);
  await swipeToEachCorner(view);
  expect(sent()).toEqual(["hello"]);
  expect(await terminalGrid(phone, program.id)).toBe(grid);

  await input(phone).focus();
  await phone.keyboard.press("x");
  await expect(size(phone)).toHaveAttribute("data-driving", "true");
  await expect.poll(() => edgesInView(phone)).toEqual(["top", "left", "bottom", "right"]);
  await phone.context().close();
});

test("a shell's page that lost its stream reattaches, and the next key typed reaches the program", async ({
  page,
}) => {
  const streams = await routeStreams(page);
  const program = await probe(page);
  const count = streams.count();
  await streams.endNewest();
  await expect.poll(() => streams.count()).toBeGreaterThan(count);
  await expect(well(page)).not.toHaveAttribute("data-away");
  await expect(size(page)).toContainText("×");
  const since = program.mark();
  await page.keyboard.press("y");
  await expect.poll(() => program.received(since)).toContain(hex("y"));
});

test("a shell's page gives up a silent socket, drops what was typed on it, and leaves the view that took over driving", async ({
  page,
}) => {
  const streams = await routeStreams(page);
  await page.clock.install();
  const program = await probe(page);
  const other = await secondView(page, program.id, "key-probe ready");
  const count = streams.count();
  streams.silenceNewest();
  // Only the test moves the pages' clock from here on.
  await page.clock.pauseAt((await page.evaluate(() => Date.now())) + 1_000);
  const since = program.mark();
  await page.keyboard.press("z");
  await input(other).focus();
  await other.keyboard.press("p");
  await expect.poll(() => program.received(since)).toContain(hex("p"));
  // Quiet for 5 s it is asked, and given up 4 s later. The page warns of that a second before.
  const words = page.locator(".terminal-words");
  await expect
    .poll(
      async () => {
        await page.clock.runFor(500);
        return words.allTextContents();
      },
      { intervals: [50], timeout: 10_000 },
    )
    .toEqual(["Checking the connection…"]);
  await page.clock.runFor(2_000);
  await page.clock.resume();
  await expect.poll(() => streams.count(), { timeout: 10_000 }).toBeGreaterThan(count);
  await expect(page.locator(".terminal-head-driven")).toHaveText(DRIVEN, { timeout: 10_000 });
  await expect(size(other)).toHaveAttribute("data-driving", "true");
  expect(program.received(since)).not.toContain(hex("z"));
});

test("a shell's page answers none of its program's terminal queries, which the holder answers", async ({
  page,
}) => {
  const sent = watchSent(page);
  const program = await probe(page, "--queries");
  const before = sent().length;
  await page.keyboard.press("?");
  // The queries come before this line on the stream, so once it shows they are parsed.
  await expect.poll(() => screen(page, program.id)).toContain("queries asked");
  expect(sent().slice(before)).toEqual(["<input>"]);
});

test("the wheel over a shell's page goes to a program that asked for the mouse", async ({
  page,
}) => {
  const program = await probe(page, "--mouse");
  const since = program.mark();
  await well(page).locator(".xterm-screen").hover();
  await page.mouse.wheel(0, -100);
  await expect.poll(() => program.received(since)).toContain(hex("\x1b[<64;"));
});

test("less in a shell's page scrolls with the wheel, and a view opened late has the history once it quits", async ({
  page,
}) => {
  const id = await shell(page);
  await run(page, "seq 1 200 > lines.txt && seq 1001 1100 && less lines.txt");
  const first = async (view: Page) => (await numbers(view, id))[0];
  await expect.poll(() => first(page), { timeout: 15_000 }).toBe(1);
  await well(page).locator(".xterm-screen").hover();
  await page.mouse.wheel(0, 400);
  await expect.poll(() => first(page)).toBeGreaterThan(1);

  const late = await secondView(page, id, String(await first(page)));
  expect(await numbers(late, id)).toEqual(await numbers(page, id));
  expect(await terminalGrid(late, id)).toBe(await terminalGrid(page, id));
  await page.keyboard.press("q");
  for (const view of [page, late]) {
    await expect.poll(() => numbers(view, id)).toEqual(upTo(1001, 1100));
  }
  await well(late).locator(".xterm-screen").hover();
  await late.mouse.wheel(0, -4_000);
  await expect(late.getByText("Position held")).toBeVisible();
  await expect(size(page)).toHaveAttribute("data-driving", "true");
});

/** A screen's rows, each without the blanks that pad it, and no blank rows after the last. */
const rows = (text: string) =>
  text
    .split("\n")
    .map((row) => row.trimEnd())
    .join("\n")
    .trimEnd();

/** The terminal's screen as its holder has it. */
async function held(page: Page, id: string): Promise<string> {
  const response = await get(page, `/v1/terminals/${id}/screen`);
  return rows(String(Reflect.get(Object(await response.json()), "text")));
}

test("a shell's page that comes back draws the frame drawn while it was away", async ({ page }) => {
  const id = await shell(page);
  // Octal escapes, so the line as typed never shows the words the program draws.
  await run(
    page,
    "printf '\\141rmed\\n'; sleep 2; printf '\\033[?1049h\\033[2J\\033[H\\033[38;5;196m\\106RAME\\033[0m'" +
      " ; printf '\\033[3;4H\\033[38;2;10;200;30m\\164ruecolour\\033[0m\\033[5;9H'; read -r next",
  );
  await expect.poll(() => screen(page, id)).toContain("\narmed");
  await page.goto("about:blank");
  await expect.poll(() => held(page, id), { timeout: 15_000 }).toBe("FRAME\n\n   truecolour");
  await page.goto(appPage(`/shells/${id}`));
  await expect
    .poll(async () => rows(await screen(page, id)), { timeout: 15_000 })
    .toBe("FRAME\n\n   truecolour");
  expect(await onAlternateScreen(page, id)).toBe(true);
  expect(await terminalCursor(page, id)).toEqual([8, 4]);
  expect((await foregrounds(page)).toSorted()).toEqual(["#0ac81e", "196"]);
});

test("a watching view of a shell follows wrapped and scrolled cells through its driver's resize", async ({
  page,
}) => {
  const id = await shell(page);
  await run(page, "echo driven");
  await expect(size(page)).toHaveAttribute("data-driving", "true");
  const watching = await secondView(page, id, "driven");
  await watching.setViewportSize({ width: 600, height: 500 });
  // The fleet and Details leave a window of 1280 a terminal as wide as one of 880 has.
  for (const width of [900, 1050]) {
    const before = await terminalGrid(page, id);
    await page.setViewportSize({ width, height: 720 });
    await expect.poll(() => terminalGrid(page, id)).not.toBe(before);
    await run(page, "seq 1 100; printf '%0300d\\n' 1; printf '\\033[3;7Hmarker'; read -r next");
    await expect.poll(() => terminalCursor(watching, id)).toEqual([12, 2]);
    expect(await terminalGrid(watching, id)).toBe(await terminalGrid(page, id));
    const top = await viewportTop(watching, id);
    const shown = (await screen(watching, id)).split("\n").slice(top).join("\n");
    expect(rows(shown)).toBe(await held(page, id));
    await page.keyboard.press("Enter");
    await expect.poll(() => screen(page, id)).toMatch(PROMPT);
  }
});

test("a phone watching a shell opens at its live bottom, and scrolls past the grid's edge into history and back", async ({
  page,
  browser,
}) => {
  await page.setViewportSize(DESKTOP);
  const id = await shell(page);
  await run(page, "seq 1 200");
  await expect.poll(() => screen(page, id)).toContain("199\n200");
  const { phone, sent, swipe } = await phoneView(browser, id);
  await expect.poll(() => screen(phone, id)).toContain("199\n200");
  await expect.poll(() => atBottom(phone, id)).toBe(true);
  // The first swipe can end at the grid's top edge; one of the next goes on into the history.
  await expect(async () => {
    await swipe(0, 300);
    expect(await atBottom(phone, id)).toBe(false);
  }).toPass({ timeout: 10_000 });
  await expect(async () => {
    await swipe(0, -300);
    expect(await atBottom(phone, id)).toBe(true);
  }).toPass({ timeout: 10_000 });
  expect(sent()).toEqual(["hello"]);
  await expect(size(page)).toHaveAttribute("data-driving", "true");
  await phone.context().close();
});

test("a new shell starts at the room the page has for the one shown", async ({ page }) => {
  await page.setViewportSize({ width: 1500, height: 820 });
  await page.goto(appPage());
  const newShell = page
    .getByRole("navigation", { name: "Rail" })
    .getByRole("button", { name: "New shell" });
  /** Presses New shell, and gives the size it asked for once the shell is at its prompt. */
  const press = async () => {
    const answer = page.waitForResponse(
      (r) => r.request().method() === "POST" && r.url().endsWith("/v1/shells"),
    );
    await newShell.click();
    const answered = await answer;
    const id = String(Reflect.get(Object(await answered.json()), "terminalId"));
    closeLater(id);
    await expect(page).toHaveURL(new RegExp(`/shells/${id}$`));
    await expect.poll(() => screen(page, id), { timeout: 15_000 }).toMatch(PROMPT);
    const sent = Object(answered.request().postDataJSON());
    return { asked: `${sent.cols}x${sent.rows}`, grid: await terminalGrid(page, id) };
  };
  const first = await press();
  const second = await press();
  // The first view of a shell sizes it, so its grid is the page's own room.
  expect([first.asked, second.asked]).toEqual(["undefinedxundefined", first.grid]);
});
