import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Browser, BrowserContextOptions, CDPSession, Page } from "@playwright/test";
import { readKeyLog } from "../support/key-log.ts";
import { runAsNextAgent } from "../support/programs.ts";
import {
  atBottom,
  daemonHome,
  expect,
  gliding,
  onAlternateScreen,
  openSecondView,
  screen,
  status,
  terminalGrid,
  test,
  twoFrames,
  viewportTop,
} from "./page.ts";
import { workDir } from "./env.ts";

// The page's terminal against the real daemon and a holder. Each test launches an agent from the
// page whose program is a key probe: the probe logs exactly the bytes the program receives, and
// the page's outgoing WebSocket frames show what the browser sent.

const work = workDir();
const probe = fileURLToPath(new URL("../support/key-probe.ts", import.meta.url));

/** The id of the agent launched last, from the daemon's state. */
function newestAgentId(state: unknown): string {
  const agents: unknown = Reflect.get(Object(state), "agents");
  const id: unknown = Array.isArray(agents) ? Reflect.get(Object(agents.at(-1)), "id") : undefined;
  if (typeof id !== "string") throw new Error("the daemon's state lists no agent");
  return id;
}

async function terminalBox(page: Page) {
  const box = await page
    .getByRole("region", { name: "terminal" })
    .locator(".xterm-screen")
    .boundingBox();
  if (box === null) throw new Error("no terminal on the page");
  return box;
}

interface Probe {
  readonly agentId: string;
  /** How much the program has received so far: a point to read on from. */
  mark(): number;
  /** What the program received after `mark`, as hex. */
  received(mark?: number): string;
  /** Binary frames the page sent: what the browser typed, or answered. */
  readonly sent: Buffer[];
  /** Each stream the page opened, when it opened and when it closed. */
  readonly sockets: readonly { opened: number; closed?: number }[];
}

/** Launches an agent from the page whose program is the key probe, run with `options`. */
async function launchProbe(page: Page, ...options: string[]): Promise<Probe> {
  const sent: Buffer[] = [];
  const sockets: { opened: number; closed?: number }[] = [];
  page.on("websocket", (ws) => {
    // The dev server's hot-reload socket is not a terminal's.
    if (!ws.url().includes("/v1/terminals/")) return;
    const socket: { opened: number; closed?: number } = { opened: Date.now() };
    sockets.push(socket);
    ws.on("close", () => (socket.closed = Date.now()));
    ws.on("framesent", ({ payload }) => {
      if (typeof payload !== "string") sent.push(payload);
    });
  });
  const log = join(work, `keys-${Date.now().toString(36)}.log`);
  const agentId = await runAsNextAgent(
    daemonHome(),
    [process.execPath, probe, log, ...options],
    async () => {
      await page.goto("/");
      await page.getByPlaceholder("/path/to/project").fill(work);
      await page.getByRole("button", { name: "Launch Claude Code" }).click();
      await expect(page.getByRole("region", { name: "terminal" })).toBeVisible();
      return newestAgentId(await (await page.request.get("/v1/state")).json());
    },
    (done, what) => expect.poll(done, { message: what, timeout: 20_000 }).toBe(true),
  );
  await expect.poll(() => screen(page), { timeout: 10_000 }).toContain("key-probe ready");
  // What had arrived, not a time: a chunk logged in the same millisecond as a time would count.
  const all = () =>
    readKeyLog(log)
      .map((a) => a.hex)
      .join("");
  return {
    agentId,
    mark: () => all().length,
    received: (mark = 0) => all().slice(mark),
    sent,
    sockets,
  };
}

test("opens the shortcut list by its key and its button, narrows it, and gives focus back", async ({
  page,
}) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const list = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  const filter = list.getByRole("searchbox", { name: "Filter shortcuts" });
  const since = program.mark();
  // Mod+/, Ctrl+Shift+/ here, from the terminal: the program is sent nothing for it.
  await page.keyboard.press("Control+Shift+Slash");
  await expect(filter).toBeFocused();
  await expect(list.getByText("Needs you", { exact: true })).toBeVisible();
  await filter.fill("shell");
  await expect(list.getByText("Next shell", { exact: true })).toBeVisible();
  await expect(list.getByText("Needs you", { exact: true })).toHaveCount(0);
  // The first Escape empties the filter, the second closes the list.
  await page.keyboard.press("Escape");
  await expect(filter).toHaveValue("");
  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(
    page.getByRole("region", { name: "terminal" }).locator(".xterm-helper-textarea"),
  ).toBeFocused();
  // The list took focus from the terminal and gave it back, which the program is told; no key.
  const focusReports = new RegExp(`^(${hex("\x1b[O")}|${hex("\x1b[I")})*$`);
  expect(program.received(since)).toMatch(focusReports);

  const keys = page
    .getByRole("navigation", { name: "fleet" })
    .getByRole("button", { name: /^Keys/ });
  await keys.click();
  await expect(filter).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await expect(keys).toBeFocused();
});

test("sends ? typed in the terminal to the program, not to the shortcut list", async ({ page }) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const since = program.mark();
  await page.keyboard.press("?");
  await expect.poll(() => program.received(since)).toBe(hex("?"));
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toHaveCount(0);
});

/** Opens the page afresh on the same terminal, which gets the lines from its holder's history. */
async function reopen(page: Page): Promise<void> {
  await page.reload();
  // Back to the fleet first: a phone shows the list only there, not beside an agent.
  await page.getByRole("button", { name: "Fleet", exact: true }).click();
  await page.getByRole("list", { name: "agents" }).getByRole("button").last().click();
  await expect.poll(() => screen(page), { timeout: 10_000 }).toContain("key-probe ready");
}

const hex = (text: string) => Buffer.from(text, "latin1").toString("hex");

/**
 * Clicks or taps into the terminal, which takes the lease, and waits for the program to be told
 * of the focus as well: the report can reach it after the lease reaches the page, and would
 * otherwise land among the keys a test types next.
 */
async function drive(
  page: Page,
  program: Probe,
  gesture: "click" | "tap" = "click",
): Promise<void> {
  const mark = program.mark();
  const terminal = page.getByRole("region", { name: "terminal" }).locator(".xterm-screen");
  await (gesture === "click" ? terminal.click() : terminal.tap());
  await expect(status(page)).toHaveText("Driving");
  await expect
    .poll(() => program.received(mark), {
      message: "no focus-in report from the program after engaging",
      timeout: 10_000,
    })
    .toContain(hex("\x1b[I"));
}

/**
 * How long after the lost stream closed its replacement opened: the last two streams, since
 * React's development mode opens and drops one more as the page mounts.
 */
function reattachDelay(sockets: Probe["sockets"]): number {
  const [lost, replacement] = sockets.slice(-2);
  if (lost?.closed === undefined || replacement === undefined) return Number.POSITIVE_INFINITY;
  return replacement.opened - lost.closed;
}

/**
 * Passes every terminal stream the page opens through the test. `silenceNewest` cuts the latest
 * both ways, as a laptop's socket is after it sleeps: open as far as the page can tell, reaching
 * nothing. `endNewest` ends the latest as the daemon does when it loses the terminal's stream
 * while the terminal lives on: an `ended` frame, `disconnected`, then the close. `holdNewest`
 * keeps what the daemon sends on the latest from the page, as a slow link would, and `holdNew`
 * does so on each stream opened from then on, until the newest's `release` lets it through in
 * order, all of it or up to and including its first frame of a type. `saidOnNewest` and
 * `heldOnNewest` are the types of the frames the page sent on the latest, and of those held on it.
 */
async function routeStreams(page: Page) {
  type Message = string | Buffer;
  const typeOf = (message: Message) =>
    typeof message === "string" ? String(Reflect.get(Object(JSON.parse(message)), "type")) : "";
  const streams: {
    silent: boolean;
    held: Message[] | undefined;
    said: string[];
    end: () => Promise<void>;
    release: (through?: string) => void;
  }[] = [];
  let holdingNew = false;
  await page.routeWebSocket(/\/v1\/terminals\//, (ws) => {
    const server = ws.connectToServer();
    const stream = {
      silent: false,
      held: holdingNew ? ([] as Message[]) : undefined,
      said: [] as string[],
      end: async () => {
        stream.silent = true;
        ws.send(JSON.stringify({ type: "ended", reason: "disconnected" }));
        await Promise.all([ws.close(), server.close()]);
      },
      release: (through?: string) => {
        const held = stream.held ?? [];
        const upTo = through === undefined ? -1 : held.findIndex((m) => typeOf(m) === through);
        if (through !== undefined && upTo < 0) throw new Error(`no ${through} frame is held`);
        const passed = upTo < 0 ? held.splice(0) : held.splice(0, upTo + 1);
        if (upTo < 0) stream.held = undefined;
        for (const message of passed) ws.send(message);
      },
    };
    streams.push(stream);
    ws.onMessage((message) => {
      stream.said.push(typeOf(message));
      return stream.silent || server.send(message);
    });
    server.onMessage((message) => {
      if (stream.silent) return;
      if (stream.held === undefined) ws.send(message);
      else stream.held.push(message);
    });
    // A dead socket's close never reaches the daemon either: it keeps the attachment, whose
    // pings the test's own connection goes on answering.
    ws.onClose(() => stream.silent || server.close());
    server.onClose(() => ws.close());
  });
  const newest = () => {
    const stream = streams.at(-1);
    if (stream === undefined) throw new Error("the page opened no terminal stream");
    return stream;
  };
  return {
    count: () => streams.length,
    silenceNewest: () => {
      newest().silent = true;
    },
    endNewest: () => newest().end(),
    holdNewest: () => {
      newest().held = [];
      return newest().release;
    },
    holdNew: () => {
      holdingNew = true;
      return (through?: string) => {
        if (through === undefined) holdingNew = false;
        newest().release(through);
      };
    },
    saidOnNewest: () => (streams.length === 0 ? [] : newest().said),
    heldOnNewest: () => (newest().held ?? []).map(typeOf),
  };
}

/** What a view that drove shows once another view, on the device every spec pairs as, takes the lease. */
const TAKEN_OVER = "Viewing — e2e is driving";

test("sends ESC CR for Shift+Enter, and a plain CR for Enter", async ({ page }) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const since = program.mark();
  await page.keyboard.press("Shift+Enter");
  await page.keyboard.press("Enter");
  await expect.poll(() => program.received(since)).toBe(hex("\x1b\r\r"));
});

test("keeps an app key from the program, and sends it a chord the app doesn't bind", async ({
  page,
}) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const dock = page.getByRole("region", { name: "shells" });
  const since = program.mark();
  // Mod+J, Ctrl+Shift+J here: the dock's key, which leaves focus in the terminal.
  await page.keyboard.press("Control+Shift+KeyJ");
  await expect(dock.getByRole("button", { name: "Show shells (0)" })).toBeVisible();
  // Mod+↑ with one agent steps round to that agent; Mod+← is no app key.
  await page.keyboard.press("Control+Shift+ArrowUp");
  await page.keyboard.press("Control+Shift+ArrowLeft");
  await expect.poll(() => program.received(since)).toBe(hex("\x1b[1;6D"));
  expect(new URL(page.url()).hash).toBe(`#/agent/${program.agentId}`);
  await page.keyboard.press("Control+Shift+KeyJ");
  await expect(dock.getByRole("button", { name: "Hide shells" })).toBeVisible();
});

test("sends F6 typed into the terminal to the program, with the app's keys listening", async ({
  page,
}) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const since = program.mark();
  await page.keyboard.press("F6");
  await page.keyboard.press("Alt+F6");
  await expect.poll(() => program.received(since)).toBe(hex("\x1b[17~\x1b[17;3~"));
  expect(new URL(page.url()).hash).toBe(`#/agent/${program.agentId}`);
});

test("goes to Needs you and Tasks by their keys from a terminal, and back to the agent", async ({
  page,
}) => {
  const program = await launchProbe(page);
  await drive(page, program);
  // The hash changes as the key is pressed; what a key does next depends on the view drawn for it.
  await page.keyboard.press("Control+Shift+KeyI");
  await expect(page.getByRole("region", { name: "inbox" })).toBeVisible();
  expect(new URL(page.url()).hash).toBe("#/inbox");
  await page.keyboard.press("Control+Shift+KeyO");
  await expect(page.getByRole("region", { name: "tasks" })).toBeVisible();
  expect(new URL(page.url()).hash).toBe("#/tasks");
  await page.keyboard.press("Control+Shift+Semicolon");
  await expect.poll(() => new URL(page.url()).hash).toBe(`#/agent/${program.agentId}`);
  await page.keyboard.press("Control+Shift+KeyE");
  await expect(
    page.getByRole("list", { name: "agents" }).locator('button[aria-current="true"]'),
  ).toBeFocused();
});

test("leaves an app key to an open dialog, doing nothing behind it", async ({ page }) => {
  const program = await launchProbe(page);
  await drive(page, program);
  await page
    .getByRole("article", { name: "agent" })
    .getByRole("button", { name: "Close agent…" })
    .click();
  const dialog = page.getByRole("alertdialog", { name: "Close agent" });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Control+Shift+KeyI");
  await page.keyboard.press("Control+Shift+KeyO");
  // Escape is the dialog's, so it closing shows the keys before it reached the dialog too.
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  expect(new URL(page.url()).hash).toBe(`#/agent/${program.agentId}`);
  await expect(page.getByRole("region", { name: "inbox" })).toHaveCount(0);
});

test("takes a scrolled-back view to the bottom for a key the app binds, as a typed key does", async ({
  page,
}) => {
  const program = await launchProbe(page, "--lines=200");
  await reopen(page);
  await drive(page, program);
  for (const key of ["Shift+Enter", "F6"]) {
    await page.mouse.wheel(0, -400);
    await expect.poll(() => atBottom(page)).toBe(false);
    await page.keyboard.press(key);
    await expect.poll(() => atBottom(page)).toBe(true);
  }
});

test("sends the wheel as mouse reports to a program that asked for them", async ({ page }) => {
  const program = await launchProbe(page, "--mouse");
  await drive(page, program);
  const since = program.mark();
  await page.mouse.wheel(0, -100);
  await expect.poll(() => program.received(since)).toContain(hex("\x1b[<64;"));
});

test("scrolls the page's own scrollback on the normal screen, sending nothing", async ({
  page,
}) => {
  const program = await launchProbe(page, "--lines=200");
  await reopen(page);
  await drive(page, program);
  const [top, before] = [await viewportTop(page), program.sent.length];
  await page.mouse.wheel(0, -400);
  await expect.poll(() => viewportTop(page)).toBeLessThan(top);
  expect(program.sent.length).toBe(before);
});

test("sends nothing for the wheel over an agent on its alternate screen", async ({ page }) => {
  const program = await launchProbe(page, "--lines=200", "--alternate-on-key");
  await reopen(page);
  await drive(page, program);
  await page.keyboard.type("!");
  await expect.poll(() => onAlternateScreen(page)).toBe(true);
  const [top, before, since] = [await viewportTop(page), program.sent.length, program.mark()];
  await page.mouse.wheel(0, -400);
  // Input is delivered in order: once this key arrives, anything the wheel sent has too.
  await page.keyboard.type("s");
  await expect.poll(() => program.received(since)).toContain(hex("s"));
  expect([await viewportTop(page), program.sent.length, program.received(since)]).toEqual([
    top,
    before + 1,
    hex("s"),
  ]);
});

test("scrolls the scrollback with a swipe on a touch screen", async ({ browser }) => {
  const context = await browser.newContext({ hasTouch: true });
  const page = await context.newPage();
  await launchProbe(page, "--lines=200");
  await reopen(page);
  const box = await terminalBox(page);
  const top = await viewportTop(page);
  const cdp = await context.newCDPSession(page);
  const x = box.x + box.width / 2;
  const at = (y: number) => [{ x, y }];
  // The page may be scrolled to the terminal's cursor, its top above the window: swipe from the
  // top of what shows.
  const start = Math.max(box.y, 0) + 20;
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: at(start) });
  for (let step = 1; step <= 10; step++) {
    const touchPoints = at(start + step * 30);
    await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints });
  }
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await expect.poll(() => viewportTop(page)).toBeLessThan(top);
  await context.close();
});

/** A finger at `y` on the terminal, half way across. */
async function touchAt(page: Page) {
  const box = await terminalBox(page);
  const x = box.x + box.width / 2;
  return { from: Math.max(box.y, 0) + 20, at: (y: number) => [{ x, y }] };
}

/**
 * A swipe of 300 px down the terminal. A flick's events carry times 10 ms apart, so its speed
 * doesn't depend on how fast the runner sends them; a drag moves in real time and pauses before
 * it lifts.
 */
async function swipe(page: Page, cdp: CDPSession, how: "flick" | "drag"): Promise<void> {
  const { from, at } = await touchAt(page);
  const start = Date.now() / 1000;
  const when = (step: number) => (how === "flick" ? { timestamp: start + step * 0.01 } : {});
  const send = (
    type: "touchStart" | "touchMove" | "touchEnd",
    touchPoints: { x: number; y: number }[],
    step: number,
  ) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints, ...when(step) });
  await send("touchStart", at(from), 0);
  for (let step = 1; step <= 10; step++) {
    await send("touchMove", at(from + step * 30), step);
    if (how === "drag") await page.waitForTimeout(40);
  }
  if (how === "drag") await page.waitForTimeout(300);
  await send("touchEnd", [], 11);
}

/** The view's top line once it has settled: the same at three looks in a row, 300 ms apart. */
async function settled(page: Page): Promise<number> {
  const looks: number[] = [];
  await expect
    .poll(
      async () => {
        looks.push(await viewportTop(page));
        const [a, b, c] = looks.slice(-3);
        return looks.length >= 3 && a === b && b === c;
      },
      { intervals: [300] },
    )
    .toBe(true);
  return looks.at(-1) ?? Number.NaN;
}

/** Rows the view moved for a swipe, once it settles. */
async function swiped(page: Page, cdp: CDPSession, how: "flick" | "drag"): Promise<number> {
  const before = await viewportTop(page);
  await swipe(page, cdp, how);
  return before - (await settled(page));
}

/**
 * The rows a drag and then a flick moved the view, with the height of a row, so a failed
 * assertion on them says what the page did.
 */
async function swipes(page: Page, cdp: CDPSession) {
  const dragged = await swiped(page, cdp, "drag");
  const flicked = await swiped(page, cdp, "flick");
  const rows = Number((await terminalGrid(page))?.split("x")[1]);
  const rowHeight = (await terminalBox(page)).height / rows;
  return { dragged, flicked, rows, rowHeight };
}

/** A page on a touch screen showing a program with `lines` of scrollback, at the bottom of it. */
async function touchPage(browser: Browser, options: BrowserContextOptions = {}, lines = 400) {
  const context = await browser.newContext({ hasTouch: true, ...options });
  const page = await context.newPage();
  const program = await launchProbe(page, `--lines=${lines}`);
  await reopen(page);
  return { context, page, program, cdp: await context.newCDPSession(page) };
}

test("carries a quick swipe on after the finger lifts, and stops a slow one where it lifts", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchPage(browser);
  const rows = await swipes(page, cdp);
  const { dragged, flicked } = rows;
  // A glide at the flick's 3 px/ms adds several times the drag's 300 px; 1.5 times leaves room
  // for a runner too loaded to draw every frame.
  expect({ ...rows, moved: [dragged > 0, flicked >= dragged * 1.5] }).toMatchObject({
    moved: [true, true],
  });
  await context.close();
});

test("stops a quick swipe where the finger lifts when the system asks for less motion", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchPage(browser, { reducedMotion: "reduce" });
  const rows = await swipes(page, cdp);
  const { dragged, flicked } = rows;
  expect({ ...rows, moved: [dragged > 0, Math.abs(flicked - dragged) <= 1] }).toMatchObject({
    moved: [true, true],
  });
  await context.close();
});

const gridRows = async (page: Page) => Number((await terminalGrid(page))?.split("x")[1]);

/**
 * Makes the page 100 px shorter and waits for the terminal's grid to follow: with nobody driving,
 * the view's size is the terminal's.
 */
async function shorten(page: Page): Promise<void> {
  const rows = await gridRows(page);
  const { width, height } = page.viewportSize() ?? { width: 1280, height: 720 };
  await page.setViewportSize({ width, height: height - 100 });
  await expect.poll(() => gridRows(page)).toBeLessThan(rows);
}

test("keeps the terminal's top in view when its grid shrinks under the cursor", async ({
  page,
}) => {
  await launchProbe(page, "--lines=400");
  await reopen(page);
  await shorten(page);
  await twoFrames(page);
  const host = page.getByRole("region", { name: "terminal" }).locator(".terminal-host");
  expect(await host.evaluate((element) => element.scrollTop)).toBe(0);
});

/**
 * Flicks up the scrollback until the view reaches its top, letting each glide run out or reach
 * the top before the next: a new touch would stop it. Returns as soon as the top is in view.
 */
async function flickToTop(page: Page, cdp: CDPSession): Promise<void> {
  for (let i = 0; i < 20 && (await viewportTop(page)) > 0; i++) {
    await swipe(page, cdp, "flick");
    await expect
      .poll(async () => (await viewportTop(page)) === 0 || !(await gliding(page)), {
        intervals: [20],
        timeout: 5000,
      })
      .toBe(true);
  }
}

test("stops a glide at once for a key", async ({ browser }) => {
  const { context, page, program, cdp } = await touchPage(browser);
  // Driving sizes the terminal to this view, and its screen is drawn again: a flick waits for that.
  await drive(page, program);
  await settled(page);
  await swipe(page, cdp, "flick");
  await expect.poll(() => gliding(page)).toBe(true);
  await page.keyboard.press("x");
  const stoppedAt = await viewportTop(page);
  expect([await gliding(page), await settled(page)]).toEqual([false, stoppedAt]);
  await context.close();
});

test("stops a glide at once for the next touch", async ({ browser }) => {
  const { context, page, cdp } = await touchPage(browser);
  await swipe(page, cdp, "flick");
  await expect.poll(() => gliding(page)).toBe(true);
  const { from, at } = await touchAt(page);
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: at(from) });
  const stoppedAt = await viewportTop(page);
  expect([await gliding(page), await settled(page)]).toEqual([false, stoppedAt]);
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await context.close();
});

test("ends a glide at the top of the scrollback", async ({ browser }) => {
  // A few flicks' worth, so one reaches the top while it still has speed to spare.
  const { context, page, cdp } = await touchPage(browser, {}, 80);
  await flickToTop(page, cdp);
  expect(await viewportTop(page)).toBe(0);
  // At once, not once it would have slowed to a stop on its own, a second or so later.
  await expect.poll(() => gliding(page), { intervals: [20], timeout: 200 }).toBe(false);
  await context.close();
});

test("moves the lease to the view clicked on another device, and its first key arrives", async ({
  page,
  browser,
}) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const phone = await openSecondView(browser, "key-probe ready");
  await drive(phone, program);
  await expect(status(page)).toContainText(TAKEN_OVER);
  // Read out to a screen reader too, once it has held for a second.
  await expect(page.locator('section[aria-label="terminal"] [aria-live="polite"]')).toContainText(
    TAKEN_OVER,
  );
  const since = program.mark();
  await phone.keyboard.type("x");
  await expect.poll(() => program.received(since)).toContain(hex("x"));
  await phone.context().close();
});

test("sends the keys typed after a focus, before the lease it asked for comes back", async ({
  page,
}) => {
  const streams = await routeStreams(page);
  const program = await launchProbe(page);
  await expect(status(page)).toHaveText("Viewing — click to type");
  const release = streams.holdNewest();
  const since = program.mark();
  // Focused as Tab or a script does it, with no click: the focus alone engages the view.
  await page.getByRole("textbox", { name: "Terminal input" }).focus();
  await page.keyboard.type("ab");
  release();
  await expect(status(page)).toHaveText("Driving");
  await expect.poll(() => program.received(since)).toContain(hex("ab"));
});

test("sends the keys typed once a view focused while it opened has attached, before its lease comes back", async ({
  page,
}) => {
  const streams = await routeStreams(page);
  const program = await launchProbe(page);
  const release = streams.holdNew();
  await page.reload();
  await page.getByRole("button", { name: "Fleet", exact: true }).click();
  await page.getByRole("list", { name: "agents" }).getByRole("button").last().click();
  await expect.poll(() => streams.saidOnNewest()).toContain("hello");
  await page.getByRole("textbox", { name: "Terminal input" }).focus();
  await expect.poll(() => streams.heldOnNewest()).toContain("attached");
  release("attached");
  // Its claim on attaching, which the focus asked for before there was a socket to ask on.
  await expect.poll(() => streams.saidOnNewest()).toContain("engage");
  const since = program.mark();
  await page.keyboard.type("ab");
  release();
  await expect(status(page)).toHaveText("Driving");
  await expect.poll(() => program.received(since)).toContain(hex("ab"));
});

test("leaves the lease where it is when a view that isn't driving loses focus", async ({
  page,
  browser,
}) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const phone = await openSecondView(browser, "key-probe ready");
  await drive(phone, program);
  await expect(status(page)).toContainText(TAKEN_OVER);
  // xterm.js reports losing focus, as the probe asked it to, and the report must not take the lease.
  await page.getByRole("textbox", { name: "Terminal input" }).blur();
  const since = program.mark();
  await phone.keyboard.type("k");
  await expect.poll(() => program.received(since)).toContain(hex("k"));
  await expect(status(phone)).toHaveText("Driving");
  await phone.context().close();
});

test("takes the lease when its window gains focus", async ({ page, browser }) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const phone = await openSecondView(browser, "key-probe ready");
  await phone.evaluate('window.dispatchEvent(new FocusEvent("focus"))');
  await expect(status(phone)).toHaveText("Driving");
  await expect(status(page)).toContainText(TAKEN_OVER);
  await phone.context().close();
});

test("scrolls a watching phone on a swipe without taking the lease, and takes it on a tap", async ({
  page,
  browser,
}) => {
  const program = await launchProbe(page, "--lines=200");
  await reopen(page);
  await drive(page, program);
  const phone = await openSecondView(browser, "key-probe ready", { hasTouch: true });
  const box = await terminalBox(phone);
  const cdp = await phone.context().newCDPSession(phone);
  const at = (y: number) => [{ x: box.x + box.width / 2, y }];
  // The page may be scrolled to the terminal's cursor, its top above the window.
  const start = Math.max(box.y, 0) + 20;
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: at(start) });
  for (let step = 1; step <= 10; step++) {
    const touchPoints = at(start + step * 30);
    await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints });
  }
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  const since = program.mark();
  await page.keyboard.type("w");
  await expect.poll(() => program.received(since)).toContain(hex("w"));
  await expect(status(page)).toHaveText("Driving");
  await phone.locator(".xterm-screen").tap();
  await expect(status(phone)).toHaveText("Driving");
  // Tapped again once the laptop has taken over: the phone keeps focus, so no focus event fires.
  await page.locator(".xterm-screen").click();
  await expect(status(phone)).toContainText(TAKEN_OVER);
  await phone.locator(".xterm-screen").tap();
  await expect(status(phone)).toHaveText("Driving");
  await phone.context().close();
});

test("reattaches at once after the daemon loses the terminal's stream, and drives again", async ({
  page,
}) => {
  const streams = await routeStreams(page);
  const program = await launchProbe(page);
  await drive(page, program);
  await streams.endNewest();
  await expect(status(page)).toHaveText("Reconnecting…");
  // The page still has focus, which no event will announce again: it claims the lease itself.
  await expect(status(page)).toHaveText("Driving", { timeout: 10_000 });
  // One backoff step, 250 ms, not two: the lost socket is retried once.
  expect(reattachDelay(program.sockets)).toBeLessThan(450);
  const since = program.mark();
  await page.keyboard.type("y");
  await expect.poll(() => program.received(since)).toContain(hex("y"));
});

test("gives up a socket that went silent, drops what was typed on it, and drives again", async ({
  page,
}) => {
  const streams = await routeStreams(page);
  await page.clock.install();
  const program = await launchProbe(page);
  await drive(page, program);
  const opened = streams.count();
  streams.silenceNewest();
  const before = program.mark();
  await page.keyboard.type("z");
  // Two heartbeats: a ping, then a beat that finds it unanswered, which the view warns of. The
  // beats are 10 s apart at a phase set when the view mounted, so only 20 s is sure to hold two.
  await page.clock.runFor(20_000);
  await expect(status(page)).toHaveText("Checking the connection…");
  // The second miss gives the socket up.
  await page.clock.runFor(20_000);
  await expect.poll(() => streams.count(), { timeout: 10_000 }).toBeGreaterThan(opened);
  await expect(status(page)).toHaveText("Driving", { timeout: 10_000 });
  await page.keyboard.type("y");
  await expect.poll(() => program.received(before)).toContain(hex("y"));
  // `z` went only into the silenced stream: this holds as long as nothing types it again on the new one.
  expect(program.received(before)).not.toContain(hex("z"));
});

test("comes back from a silent socket without taking the lease from a view that took it", async ({
  page,
  browser,
}) => {
  const streams = await routeStreams(page);
  await page.clock.install();
  const program = await launchProbe(page);
  await drive(page, program);
  const opened = streams.count();
  streams.silenceNewest();
  const phone = await openSecondView(browser, "key-probe ready");
  await drive(phone, program);
  await page.clock.runFor(35_000);
  await expect.poll(() => streams.count(), { timeout: 10_000 }).toBeGreaterThan(opened);
  // Back, focused, and told another view drives: it waits for the user rather than taking over.
  await expect(status(page)).toContainText(TAKEN_OVER, { timeout: 10_000 });
  const since = program.mark();
  await phone.keyboard.type("p");
  await expect.poll(() => program.received(since)).toContain(hex("p"));
  await expect(status(phone)).toHaveText("Driving");
  await phone.context().close();
});

test("answers none of the program's terminal queries itself, which its holder answers", async ({
  page,
}) => {
  const program = await launchProbe(page, "--queries");
  await drive(page, program);
  const before = program.sent.length;
  // The probe asks while the view shows it, so each query reaches the view's xterm.js live.
  await page.keyboard.press("?");
  // The queries come before the probe's line on the stream, so once it shows they are parsed.
  await expect.poll(() => screen(page), { timeout: 10_000 }).toContain("queries asked");
  expect(Buffer.concat(program.sent.slice(before)).toString("latin1")).toBe("?");
});

/** A Mac's browser, as an iPad's Safari names itself too. */
const MAC =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

/** A phone: a touch screen, which is what shows the key bar. */
const PHONE = { hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } };

const keyBar = (page: Page) => page.getByRole("toolbar", { name: "terminal keys" });

/** Taps `key` on the key bar and waits for exactly `bytes` to reach the program. */
async function tapKey(page: Page, program: Probe, key: string, bytes: string): Promise<void> {
  const before = program.mark();
  await keyBar(page).getByRole("button", { name: key, exact: true }).tap();
  // Exactly: a key that moved focus off the terminal would add a focus report.
  await expect.poll(() => program.received(before)).toBe(hex(bytes));
}

test("stops a glide when a key on the key bar is pressed", async ({ browser }) => {
  const context = await browser.newContext(PHONE);
  const phone = await context.newPage();
  const program = await launchProbe(phone, "--lines=400");
  await reopen(phone);
  await drive(phone, program, "tap");
  const cdp = await context.newCDPSession(phone);
  await swipe(phone, cdp, "flick");
  await expect.poll(() => gliding(phone)).toBe(true);
  await keyBar(phone).getByRole("button", { name: "Up arrow", exact: true }).tap();
  const stoppedAt = await viewportTop(phone);
  expect([await gliding(phone), await settled(phone)]).toEqual([false, stoppedAt]);
  await context.close();
});

test("types the keys a phone's keyboard lacks from the key bar", async ({ browser }) => {
  const phone = await (await browser.newContext(PHONE)).newPage();
  const program = await launchProbe(phone);
  // Nothing for iOS to offer to fill, correct or capitalise in what the terminal types through.
  const field = phone.getByRole("textbox", { name: "Terminal input" });
  for (const [name, value] of [
    ["autocomplete", "off"],
    ["autocapitalize", "none"],
    ["autocorrect", "off"],
    ["spellcheck", "false"],
  ] as const) {
    await expect(field).toHaveAttribute(name, value);
  }
  await drive(phone, program, "tap");
  for (const [key, bytes] of [
    ["Escape", "\x1b"],
    ["Tab", "\t"],
    ["Up arrow", "\x1b[A"],
    ["Down arrow", "\x1b[B"],
    ["Right arrow", "\x1b[C"],
    ["Left arrow", "\x1b[D"],
    ["Newline", "\x1b\r"],
    ["Enter", "\r"],
  ] as const) {
    await tapKey(phone, program, key, bytes);
  }
  const ctrl = keyBar(phone).getByRole("button", { name: "Ctrl" });
  await ctrl.tap();
  await expect(ctrl).toHaveAttribute("aria-pressed", "true");
  const since = program.mark();
  await phone.keyboard.type("c");
  await expect.poll(() => program.received(since)).toBe(hex("\x03"));
  // For one key only.
  await expect(ctrl).toHaveAttribute("aria-pressed", "false");
  await ctrl.tap();
  await tapKey(phone, program, "Right arrow", "\x1b[1;5C");
  // A key the key map sends, from an iPad's keyboard, is the key Ctrl was armed for.
  await ctrl.tap();
  const before = program.mark();
  await phone.keyboard.press("Shift+Enter");
  await expect.poll(() => program.received(before)).toBe(hex("\x1b\r"));
  await expect(ctrl).toHaveAttribute("aria-pressed", "false");
  // Hidden, it stays hidden on this device, until shown again, and takes an armed Ctrl with it.
  await ctrl.tap();
  await keyBar(phone).getByRole("button", { name: "Hide" }).tap();
  const hidden = program.mark();
  await phone.keyboard.type("c");
  await expect.poll(() => program.received(hidden)).toBe(hex("c"));
  await expect(keyBar(phone)).toHaveCount(0);
  await phone.reload();
  await expect(phone.getByRole("button", { name: "Show keys" })).toBeVisible();
  await expect(keyBar(phone)).toHaveCount(0);
  await phone.getByRole("button", { name: "Show keys" }).tap();
  await expect(keyBar(phone)).toBeVisible();
  await phone.context().close();
});

test("sends the key bar's arrows as a program in application cursor mode reads them", async ({
  browser,
}) => {
  const phone = await (await browser.newContext(PHONE)).newPage();
  const program = await launchProbe(phone, "--app-cursor");
  await drive(phone, program, "tap");
  await tapKey(phone, program, "Up arrow", "\x1bOA");
  await tapKey(phone, program, "Left arrow", "\x1bOD");
  await phone.context().close();
});

test("takes over with the first key bar key on a phone that is watching, and sends it with the next", async ({
  page,
  browser,
}) => {
  const program = await launchProbe(page);
  await drive(page, program);
  // A laptop has no key bar: its keyboard has the keys.
  await expect(keyBar(page)).toHaveCount(0);
  const phone = await openSecondView(browser, "key-probe ready", PHONE);
  const since = program.mark();
  const escape = keyBar(phone).getByRole("button", { name: "Escape" });
  await escape.tap();
  await expect(status(phone)).toHaveText("Driving");
  await expect(status(page)).toContainText(TAKEN_OVER);
  await escape.tap();
  await expect.poll(() => program.received(since)).toBe(hex("\x1b"));
  await phone.context().close();
});

test("sends Esc for Cmd+. on an Apple device, for an iPad keyboard, which has no Esc key", async ({
  browser,
}) => {
  const page = await (await browser.newContext({ userAgent: MAC })).newPage();
  const program = await launchProbe(page);
  await drive(page, program);
  const since = program.mark();
  await page.keyboard.press("Meta+Period");
  await expect.poll(() => program.received(since)).toBe(hex("\x1b"));
  await page.context().close();
});

test("keeps Ctrl armed when its key only takes over, and sends it with the next", async ({
  page,
  browser,
}) => {
  const program = await launchProbe(page);
  const phone = await openSecondView(browser, "key-probe ready", PHONE);
  await drive(phone, program, "tap");
  await drive(page, program);
  await expect(status(phone)).toContainText(TAKEN_OVER);
  // The phone's terminal still has focus, so arming Ctrl doesn't engage it: its `c` does.
  const ctrl = keyBar(phone).getByRole("button", { name: "Ctrl" });
  await ctrl.tap();
  const since = program.mark();
  await phone.keyboard.type("c");
  await expect(status(phone)).toHaveText("Driving");
  await expect(ctrl).toHaveAttribute("aria-pressed", "true");
  await phone.keyboard.type("c");
  await expect.poll(() => program.received(since)).toBe(hex("\x03"));
  await phone.context().close();
});

/** The web app manifest Chrome read for the page, or null for none. */
async function appManifest(page: Page) {
  const cdp = await page.context().newCDPSession(page);
  const manifest = await cdp.send("Page.getAppManifest");
  const { installabilityErrors } = await cdp.send("Page.getInstallabilityErrors");
  await cdp.detach();
  if (manifest.url === "") return null;
  const data: unknown = JSON.parse(manifest.data ?? "null");
  return {
    path: new URL(manifest.url).pathname,
    errors: [
      ...manifest.errors.map((e) => e.message),
      ...installabilityErrors.map((e) => e.errorId),
    ],
    display: Reflect.get(Object(data), "display"),
  };
}

// Chrome offers to install any page, manifest or not, so installability alone proves nothing.
test("offers itself as an app on a desktop that isn't a Mac, standalone in its own window", async ({
  page,
}) => {
  await page.goto("/");
  await expect
    .poll(() => appManifest(page))
    .toEqual({ path: "/manifest.webmanifest", errors: [], display: "standalone" });
});

test("leaves a Mac with no manifest, so Add to Home Screen is as it was", async ({ browser }) => {
  const page = await (await browser.newContext({ userAgent: MAC })).newPage();
  await page.goto("/");
  await expect(page.getByRole("button", { name: "Launch Claude Code" })).toBeVisible();
  expect(await appManifest(page)).toBeNull();
  await page.context().close();
});

test("asks before a close while Ctrl is down in a terminal, and says why once the user stays", async ({
  page,
}) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const dialogs: string[] = [];
  page.on("dialog", (dialog) => {
    dialogs.push(dialog.type());
    void dialog.dismiss();
  });
  await page.keyboard.down("Control");
  await page.close({ runBeforeUnload: true });
  await expect.poll(() => dialogs).toEqual(["beforeunload"]);
  await page.keyboard.up("Control");
  await expect(page.getByRole("status").filter({ hasText: "Ctrl+W" })).toHaveText(
    "Ctrl+W closes the tab, so the terminal can't get it. In Bazhen installed as an app, it can.",
  );
});

test("closes without asking once Ctrl is up", async ({ page }) => {
  const program = await launchProbe(page);
  await drive(page, program);
  const dialogs: string[] = [];
  page.on("dialog", (dialog) => {
    dialogs.push(dialog.type());
    // Accepted, so the page closes either way and the assertion below says what it saw.
    void dialog.accept();
  });
  await page.keyboard.down("Control");
  await page.keyboard.up("Control");
  await page.close({ runBeforeUnload: true });
  await expect.poll(() => page.isClosed()).toBe(true);
  expect(dialogs).toEqual([]);
});

test("never asks before a close on a Mac, which doesn't lose Ctrl+W", async ({ browser }) => {
  const page = await (await browser.newContext({ userAgent: MAC })).newPage();
  const program = await launchProbe(page);
  await drive(page, program);
  const dialogs: string[] = [];
  page.on("dialog", (dialog) => {
    dialogs.push(dialog.type());
    // Accepted, so the page closes either way and the assertion below says what it saw.
    void dialog.accept();
  });
  await page.keyboard.down("Control");
  await page.close({ runBeforeUnload: true });
  await expect.poll(() => page.isClosed()).toBe(true);
  expect(dialogs).toEqual([]);
  await page.context().close();
});

test("hints Inbox's, Tasks' and the Keys button's keys on the rail, and drops them on a phone", async ({
  page,
}) => {
  await page.goto("/");
  const rail = page.getByRole("navigation", { name: "fleet" });
  const hints = rail.locator(".button-kbd");
  for (const name of [/^Inbox/, /^Tasks/, /^Keys/]) {
    await expect(rail.getByRole("button", { name }).locator(".button-kbd")).toBeVisible();
  }
  await expect(hints).toHaveCount(3);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(hints).toHaveCount(0);
  await expect(rail.getByRole("button", { name: /^Keys/ })).toHaveCount(0);
});
