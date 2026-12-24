import { rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { Browser, Page } from "@playwright/test";
import {
  appPage,
  atBottom,
  daemonHome,
  expect,
  foregrounds,
  onAlternateScreen,
  screen,
  terminalCursor,
  terminalFontFamily,
  terminalGrid,
  test,
  viewportTop,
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

test("sends what keys.toml comes to bind, in a terminal already open", async ({ page }) => {
  // The daemon reads the file again within 30 seconds.
  test.setTimeout(90_000);
  const file = join(daemonHome(), "config/keys.toml");
  const program = await probe(page);
  await writeFile(file, '[terminal]\n"ctrl+f9" = "from the file"\n', { flag: "wx" });
  try {
    await expect(async () => {
      const since = program.mark();
      await page.keyboard.press("Control+F9");
      await expect
        .poll(() => program.received(since), { timeout: 1_000 })
        .toBe(hex("from the file"));
    }).toPass({ timeout: 45_000 });
  } finally {
    await rm(file);
  }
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

test("starts a new shell in the terminal theme the device chose, whatever the page's", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.emulateMedia({ colorScheme: "dark" });
  await page.addInitScript({ content: `localStorage.setItem("bazhen.terminalTheme", "light");` });
  await page.goto(appPage());
  await page
    .getByRole("navigation", { name: "Rail" })
    .getByRole("button", { name: "New shell" })
    .click();
  await expect(page).toHaveURL(/\/shells\/term_/);
  closeLater(new URL(page.url()).pathname.replace("/shells/", ""));
  await expect(page.locator("section.terminal")).toHaveAttribute("data-terminal", "light");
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

test("looking at, clicking and focusing a shell another view drives leave it driving; the first key typed takes over", async ({
  page,
}) => {
  const program = await probe(page);
  const watching = await page.context().newPage();
  const sent = watchSent(watching);
  await watching.goto(appPage(`/shells/${program.id}`));
  await expect.poll(() => screen(watching, program.id)).toContain("key-probe ready");
  await expect(watching.locator(".terminal-head-driven")).toHaveText(DRIVEN);
  await well(watching).locator(".xterm-screen").click();
  await expect(input(watching)).toBeFocused();
  await watching.evaluate('window.dispatchEvent(new FocusEvent("focus"))');
  // The program asked for focus reports, so one that took the terminal over would be here too.
  expect(sent()).toContain("hello");
  expect(sent().filter((type) => type !== "hello")).toEqual([]);
  await expect(size(page)).toContainText("this window");

  const since = program.mark();
  await watching.keyboard.press("x");
  await expect(size(watching)).toContainText("this window");
  await expect(page.locator(".terminal-head-driven")).toHaveText(DRIVEN);
  await watching.keyboard.press("y");
  await expect.poll(() => program.received(since)).toMatch(new RegExp(`${hex("y")}$`));
  expect(program.received(since).split(hex("x"))).toHaveLength(2);
  expect(sent().filter((type) => type === "engage")).toHaveLength(1);
});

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
  test(`a shell's terminal ${how} gives up the lease and leaves the size alone until it is shown and typed in`, async ({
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
    await show(page, program.id);
    await expect(size(page)).toContainText(String(grid).replace("x", "×"));
    // Longer than a new size has to hold before the page passes it on.
    await page.waitForTimeout(500);
    expect(await terminalGrid(watching, program.id)).toBe(grid);

    const since = program.mark();
    await input(page).focus();
    await page.keyboard.press("y");
    await expect(size(page)).toContainText("this window");
    await expect(watching.locator(".terminal-head-driven")).toHaveText(DRIVEN);
    await expect.poll(() => program.received(since)).toMatch(new RegExp(`${hex("\x1b[Iy")}$`));
    await expect.poll(() => terminalGrid(watching, program.id)).not.toBe(grid);
  });
}

/** Opens the shell on a phone, whose swipes stop where the finger lifts, and says what it sends. */
async function phoneView(browser: Browser, id: string) {
  const context = await browser.newContext({
    hasTouch: true,
    isMobile: true,
    viewport: { width: 390, height: 844 },
    reducedMotion: "reduce",
  });
  const phone = await context.newPage();
  const sent = watchSent(phone);
  await phone.goto(appPage(`/shells/${id}`));
  const cdp = await context.newCDPSession(phone);
  const swipe = async (dx: number, dy: number) => {
    const box = await well(phone).boundingBox();
    const at = (part: number) => ({
      x: (box?.x ?? 0) + (box?.width ?? 0) / 2 + dx * part,
      y: (box?.y ?? 0) + (box?.height ?? 0) / 2 + dy * part,
    });
    await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at(-0.5)] });
    await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [at(0.5)] });
    await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  return { phone, sent, swipe };
}

test("a phone copies a line its shell wrapped as one line, from output it saw and from a snapshot", async ({
  browser,
}) => {
  const context = await browser.newContext({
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

test("a phone shows all of a shell a desktop drives, scaled and swiped over, and takes it to its own size only by typing", async ({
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
  expect(sent()).toEqual(["hello"]);
  expect(await terminalGrid(phone, program.id)).toBe(grid);
  expect(await terminalGrid(page, program.id)).toBe(grid);

  await input(phone).focus();
  await phone.keyboard.press("x");
  await expect(size(phone)).toContainText("this window");
  await expect.poll(() => edgesInView(phone)).toEqual(["top", "left", "bottom", "right"]);
  expect(await terminalGrid(phone, program.id)).not.toBe(grid);
  await expect
    .poll(() => terminalGrid(page, program.id))
    .toBe(await terminalGrid(phone, program.id));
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
  await expect(size(phone)).toContainText("this window");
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
  const count = streams.count();
  streams.silenceNewest();
  const since = program.mark();
  await page.keyboard.press("z");
  const other = await secondView(page, program.id, "key-probe ready");
  await input(other).focus();
  await other.keyboard.press("p");
  await expect.poll(() => program.received(since)).toContain(hex("p"));
  // A ping every 10 s: one finds the last unanswered, which the page warns of, and the next gives up.
  await page.clock.runFor(20_000);
  await expect(page.locator(".terminal-words")).toHaveText("Checking the connection…");
  await page.clock.runFor(20_000);
  await expect.poll(() => streams.count(), { timeout: 10_000 }).toBeGreaterThan(count);
  await expect(page.locator(".terminal-head-driven")).toHaveText(DRIVEN, { timeout: 10_000 });
  await expect(size(other)).toContainText("this window");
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
  await expect(size(page)).toContainText("this window");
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
  const response = await page.request.get(`/v1/terminals/${id}/screen`);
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
  await expect(size(page)).toContainText("this window");
  const watching = await secondView(page, id, "driven");
  await watching.setViewportSize({ width: 600, height: 500 });
  for (const width of [880, 1050]) {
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
  await expect(size(page)).toContainText("this window");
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
