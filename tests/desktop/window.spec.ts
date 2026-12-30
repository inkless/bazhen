import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator } from "@playwright/test";
import {
  type Desktop,
  ONCE,
  type StandIn,
  VERSION,
  expect,
  quit,
  standIn,
  test,
} from "./desktop.ts";

const servers: StandIn[] = [];
const serve = async (options?: Parameters<typeof standIn>[0]) => {
  const server = await standIn(options);
  servers.push(server);
  return server;
};
test.afterEach(async () => {
  for (const server of servers.splice(0)) await server.close();
});

const isShown = ({ app }: Desktop) =>
  app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.isVisible() ?? false);

/** How many seccomp filters hold the process `pid`. */
const filters = (pid: number) =>
  Number(/^Seccomp_filters:\s*(\d+)$/m.exec(readFileSync(`/proc/${pid}/status`, "utf8"))?.[1]);

/** The page's process holds a filter that main's, which the container may filter too, doesn't. */
async function expectSandboxed(running: Desktop) {
  const main = running.app.process();
  expect(main.spawnargs).not.toContain("--no-sandbox");
  expect(filters(await running.pagePid())).toBeGreaterThan(filters(main.pid ?? 0));
}

const ABSENT = "Bazhen isn't running on this computer.";
/** Each session's own scale. A window on Wayland has 1 at first, until the desktop tells it. */
const SCALE = { x11: 1, wayland: 1.5 };

test("shows the daemon's page, with nothing of the program's in it", async ({ desktop }) => {
  const { origin } = await serve();
  const { page } = await desktop.launch(origin);
  await expect(page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
  await expect(page.frameLocator("iframe").getByText("written into the page")).toBeVisible();
  expect(
    await page.evaluate(() =>
      ["require", "process", "module", "bazhen", "electron"].filter((name) => name in window),
    ),
  ).toEqual([]);
});

/** What the page's API answers the page. */
const answered = ({ page }: Desktop) =>
  page.evaluate(async () => (await fetch("/v1/state")).status);

/** Whether the page's API lets a socket of the page's in. */
const opened = ({ page }: Desktop) =>
  page.evaluate(
    () =>
      new Promise<boolean>((resolve) => {
        const socket = new WebSocket(`ws://${location.host}/v1/views`);
        socket.addEventListener("open", () => resolve(true));
        socket.addEventListener("error", () => resolve(false));
      }),
  );

test("gets a pass over the socket before it opens the page, and shows it on all the page asks", async ({
  desktop,
}) => {
  const server = await serve();
  server.admit("one");
  desktop.gives("one");
  const running = await desktop.launch(server.origin);
  expect([await answered(running), await opened(running)]).toEqual([200, true]);
  expect(desktop.asks()).toBe(1);
});

test("gets another pass once the page is refused", async ({ desktop }) => {
  const server = await serve();
  desktop.gives("one");
  const running = await desktop.launch(server.origin);
  expect(await answered(running)).toBe(200);
  server.admit("two");
  desktop.gives("two");
  expect(await answered(running)).toBe(401);
  await expect.poll(() => answered(running)).toBe(200);
  expect(await opened(running)).toBe(true);
});

test("leaves the page be where the daemon gives no pass", async ({ desktop }) => {
  const server = await serve();
  server.admit("none");
  const running = await desktop.launch(server.origin);
  expect([await answered(running), await answered(running)]).toEqual([401, 401]);
  await expect(running.page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
});

test("keeps the page in Chromium's sandbox", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  await expectSandboxed(running);
});

test("draws for the system it is started in, sharp at a fractional scale", async ({
  desktop,
  session,
}) => {
  const { origin } = await serve();
  const { app, page } = await desktop.launch(origin);
  const platform = await app.evaluate(({ app: electronApp }) =>
    electronApp.commandLine.getSwitchValue("ozone-platform"),
  );
  await expect.poll(() => page.evaluate(() => window.devicePixelRatio)).toBe(SCALE[session]);
  expect(platform).toBe(session);
});

test("opens another site in the browser and stays where it is", async ({ desktop }) => {
  const other = await serve();
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  const { page } = running;
  await page.evaluate((url) => window.open(url, "_blank", "noopener"), `${other.origin}/opened`);
  await page.evaluate((url) => location.assign(url), `${other.origin}/went`);
  await expect.poll(running.opened).toEqual([`${other.origin}/opened`, `${other.origin}/went`]);
  expect([page.url(), other.asked, running.app.windows().length]).toEqual([`${origin}/`, [], 1]);
});

/**
 * Moves the mouse to `one`, which is in a frame just made, until the frame has it. Until the browser
 * has the new frame's picture, it gives a press there to the page around it. Playwright can't tell:
 * its check of what a click hit is a listener in the frame, where scripts are off. The mouse's move
 * goes the way of the click, and the frame's style shows it came.
 */
const reached = (one: Locator) =>
  expect
    .poll(async () => {
      await one.hover();
      return one.evaluate((element) => element.matches(":hover"));
    })
    .toBe(true);

test("opens a site linked to in a closed frame in the browser, however it is clicked", async ({
  desktop,
}) => {
  const other = await serve();
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  const { page } = running;
  // As the web app draws an HTML file of the notebook, in apps/web's Frame.tsx and framed.ts.
  await page.evaluate((url) => {
    const frame = document.createElement("iframe");
    frame.title = "A page";
    frame.setAttribute("sandbox", "allow-popups allow-popups-to-escape-sandbox");
    frame.srcdoc =
      `<base href="about:srcdoc" target="_self">` +
      `<a href="${url}/site" target="_blank" rel="noopener noreferrer">A site</a>`;
    document.body.prepend(frame);
  }, other.origin);
  const link = page.frameLocator('[title="A page"]').getByRole("link", { name: "A site" });
  await reached(link);
  await link.click();
  await link.click({ modifiers: ["Control"] });
  await link.click({ modifiers: ["Shift"] });
  await link.click({ button: "middle" });
  await expect
    .poll(running.opened)
    .toEqual(Array.from({ length: 4 }, () => `${other.origin}/site`));
  await expect(link).toBeVisible();
  expect([page.url(), other.asked, running.app.windows().length]).toEqual([`${origin}/`, [], 1]);
});

test("opens a file of the notebook in the browser and stays where it is", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  const { page } = running;
  const file = `${origin}/v1/files/tasks/LK-1/page.html`;
  await page.evaluate((url) => window.open(url, "_blank", "noopener,noreferrer"), file);
  await expect.poll(running.opened).toEqual([file]);
  expect([page.url(), running.app.windows().length]).toEqual([`${origin}/`, 1]);
});

test("opens no file, no other program and no page the page made", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  const { page } = running;
  // Chromium itself keeps a page from a file. It would follow the blob:, so only the app stops that.
  const made = await page.evaluate(() =>
    URL.createObjectURL(new Blob(["<h1>Made</h1>"], { type: "text/html" })),
  );
  for (const url of ["file:///etc/passwd", "vscode://file/etc/passwd", made]) {
    await page.evaluate((to) => window.open(to), url);
    await page.evaluate((to) => location.assign(to), url);
    // Time for a navigation nothing stopped to land.
    await page.waitForTimeout(500);
  }
  // Asked of the page, as Playwright's locators wait for a navigation the window stopped.
  const shown = await page.evaluate(() => [location.href, document.querySelector("h1")?.innerText]);
  expect(shown).toEqual([`${origin}/`, "Stand-in"]);
  expect([await running.opened(), running.app.windows().length]).toEqual([[], 1]);
});

test("follows no redirect to another site", async ({ desktop }) => {
  const other = await serve();
  const { origin } = await serve({ away: `${other.origin}/caught` });
  const { page } = await desktop.launch(origin);
  await page.evaluate(() => location.assign("/away"));
  await expect(page.getByRole("heading", { name: ABSENT })).toBeVisible();
  expect(other.asked).toEqual([]);
});

test("lets the page notify and copy, and nothing else", async ({ desktop }) => {
  const { origin } = await serve();
  const { page } = await desktop.launch(origin);
  const states = await page.evaluate(async () => {
    const names: PermissionName[] = ["notifications", "geolocation", "camera", "microphone"];
    const asked = names.map(async (name) => (await navigator.permissions.query({ name })).state);
    return Promise.all(asked);
  });
  expect(states).toEqual(["granted", "denied", "denied", "denied"]);
  await page.getByRole("textbox", { name: "Terminal" }).click();
  await page.evaluate(() => navigator.clipboard.writeText("copied"));
});

test("gives the page every key, the browser's own among them", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  const { page } = running;
  await page.getByRole("textbox", { name: "Terminal" }).click();
  const chords = [
    "Control+n",
    "Control+t",
    "Control+w",
    "Control+q",
    "Control+r",
    "Control+Shift+N",
    "Control+Shift+P",
    "Control+Shift+T",
    "Control+Alt+Shift+T",
    "Control+Shift+W",
    "Alt+f",
    "F11",
  ];
  for (const chord of chords) await page.keyboard.press(chord);
  expect(await page.evaluate(() => globalThis.keys)).toEqual(chords);
  expect([page.url(), running.app.windows().length]).toEqual([`${origin}/`, 1]);
});

/** Presses Ctrl with each of `keys` as the system would, ahead of the page, and gives its scale. */
async function pressed({ app, page }: Desktop, ...keys: string[]) {
  await app.evaluate(({ webContents }, codes) => {
    const [shown] = webContents.getAllWebContents();
    for (const keyCode of codes) {
      for (const type of ["keyDown", "keyUp"] as const) {
        shown?.sendInputEvent({ type, keyCode, modifiers: ["control"] });
      }
    }
  }, keys);
  return () => page.evaluate(() => devicePixelRatio);
}

test("zooms the page on Ctrl with + and -, keeps it for the next start, and undoes it on 0", async ({
  desktop,
  session,
}) => {
  const { origin } = await serve();
  const first = await desktop.launch(origin);
  const near = (levels: number) => SCALE[session] * 1.2 ** levels;
  await expect.poll(await pressed(first, "=", "=", "=", "-")).toBeCloseTo(near(1), 2);
  expect(await first.page.evaluate(() => globalThis.keys)).toEqual([]);
  await quit(first.app);

  const second = await desktop.launch();
  await expect.poll(await pressed(second)).toBeCloseTo(near(1), 2);
  await expect.poll(await pressed(second, "0")).toBeCloseTo(near(0), 2);
});

test("leaves a zoom key that config.toml gives to an action to the page, and has it back once it doesn't", async ({
  desktop,
  session,
}) => {
  const server = await serve();
  desktop.gives("one");
  server.binds("ctrl+0");
  const running = await desktop.launch(server.origin);
  const near = (levels: number) => SCALE[session] * 1.2 ** levels;
  const got = () => running.page.evaluate(() => globalThis.keys);
  await running.page.getByRole("textbox", { name: "Terminal" }).click();
  await expect.poll(await pressed(running, "=", "=")).toBeCloseTo(near(1), 2);
  await pressed(running, "0");
  await expect.poll(got).toEqual(["Control+0"]);
  expect(await (await pressed(running))()).toBeCloseTo(near(1), 2);

  server.binds();
  // Main asks again as Ctrl goes down, once it is a while since it did.
  await expect
    .poll(async () => (await pressed(running, "Control", "0"))(), { intervals: [500] })
    .toBeCloseTo(near(0), 2);
});

/** A key no test here presses. */
const LAST = "F9";

/**
 * Presses `keyCode` `times` with Ctrl and Shift, once the page has said what it takes, and answers
 * whether main held each press back from what has the focus, and what the page was given. A press sent
 * so that main lets through lands in the page itself, whatever has the focus: only main's word tells
 * that a frame would have had it.
 */
async function ctrlShift({ app, page }: Desktop, keyCode: string, times = 1) {
  const held = await app.evaluate(
    async ({ webContents }, asked) => {
      const [shown] = webContents.getAllWebContents();
      const seen: boolean[] = [];
      const see = (event: { defaultPrevented: boolean }, press: { type: string; key: string }) => {
        if (press.type === "keyDown" && press.key !== "Control") seen.push(event.defaultPrevented);
      };
      // After the app's own, which has decided by then.
      shown?.on("before-input-event", see);
      shown?.sendInputEvent({ type: "keyDown", keyCode: "Control", modifiers: ["control"] });
      // Main asked before this, so it is answered before this is.
      await shown?.executeJavaScript("0");
      for (let n = 0; n < asked.times; n += 1) {
        for (const type of ["keyDown", "keyUp"] as const) {
          shown?.sendInputEvent({ type, keyCode: asked.keyCode, modifiers: ["control", "shift"] });
        }
        // What main gave the page before this has come to it.
        await shown?.executeJavaScript("0");
      }
      shown?.sendInputEvent({ type: "keyUp", keyCode: "Control" });
      shown?.off("before-input-event", see);
      for (const type of ["keyDown", "keyUp"] as const) {
        shown?.sendInputEvent({ type, keyCode: asked.last });
      }
      return seen;
    },
    { keyCode, times, last: LAST },
  );
  // A script may come to the page before a key sent ahead of it, but the keys come in their order.
  await expect.poll(() => page.evaluate(() => globalThis.keys)).toContain(LAST);
  const given = await page.evaluate(() => globalThis.keys.splice(0));
  return { held, given: given.filter((key) => key !== LAST) };
}

/** Whether main sees the keyboard in a frame of the page, not in the page itself. */
const isInFrame = ({ app }: Desktop) =>
  app.evaluate(({ webContents }) => {
    const [shown] = webContents.getAllWebContents();
    return shown?.focusedFrame !== null && shown?.focusedFrame !== shown?.mainFrame;
  });

test("gives the page a key it takes from a frame that has the focus, and leaves the frame every other", async ({
  desktop,
}) => {
  const server = await serve();
  server.adds(
    `<iframe title="A page" sandbox="" srcdoc="<textarea aria-label='Text'></textarea>"></iframe>` +
      `<script>window.takes = ["ctrl+shift+arrowleft"];` +
      `addEventListener("bazhen-presses", (asked) => asked.detail.push(...window.takes))</script>`,
  );
  const running = await desktop.launch(server.origin);
  const { page } = running;
  const text = page.frameLocator('[title="A page"]').getByRole("textbox", { name: "Text" });
  await reached(text);
  await text.click();
  await expect.poll(() => isInFrame(running)).toBe(true);
  const once = ["Control+Shift+ArrowLeft"];
  expect(await ctrlShift(running, "Left")).toEqual({ held: [true], given: once });
  expect((await ctrlShift(running, "Right")).held).toEqual([false]);

  await page.evaluate(() => Object.assign(window, { takes: [] }));
  expect((await ctrlShift(running, "Left")).held).toEqual([false]);

  // The page's own keys come to it once, as before.
  await page.evaluate(() => Object.assign(window, { takes: ["ctrl+shift+arrowleft"] }));
  await page.getByRole("textbox", { name: "Terminal" }).click();
  await expect.poll(() => isInFrame(running)).toBe(false);
  expect(await ctrlShift(running, "Left")).toEqual({ held: [false], given: once });
});

test("goes on from a frame that a key took away: that key again, held, and then what is typed", async ({
  desktop,
}) => {
  const server = await serve();
  // As the web app's page does on Back, which leads from a file to an agent's terminal.
  server.adds(
    `<iframe title="A page" sandbox="" srcdoc="<textarea aria-label='Text'></textarea>"></iframe>` +
      `<script>addEventListener("bazhen-presses", (asked) => asked.detail.push("ctrl+shift+BracketLeft"));` +
      `addEventListener("keydown", (event) => { if (event.code !== "BracketLeft") return;` +
      ` event.preventDefault(); document.querySelector('[title="A page"]')?.remove();` +
      ` document.querySelector("textarea").focus(); })</script>`,
  );
  const running = await desktop.launch(server.origin);
  const { page } = running;
  const text = page.frameLocator('[title="A page"]').getByRole("textbox", { name: "Text" });
  await reached(text);
  await text.click();
  await expect.poll(() => isInFrame(running)).toBe(true);
  // The second is the page's own, as the frame is gone.
  const { held, given } = await ctrlShift(running, "[", 2);
  expect(held).toEqual([true, false]);
  expect(given).toHaveLength(2);
  // This goes to what has the focus, as a key of the keyboard's does.
  await page.keyboard.type("a");
  await expect(page.getByRole("textbox", { name: "Terminal" })).toHaveValue("a");
});

/** Where the window is and how large. */
const bounds = ({ app }: Desktop) =>
  app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.getBounds());
const size = async (running: Desktop) => {
  const { width, height } = (await bounds(running)) ?? {};
  return { width, height };
};
const isFullScreen = ({ app }: Desktop) =>
  app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.isFullScreen());
const setFullScreen = ({ app }: Desktop, to: boolean) =>
  app.evaluate(({ BaseWindow }, full) => {
    BaseWindow.getAllWindows()[0]?.setFullScreen(full);
  }, to);

const PLACED = { x: 210, y: 130, width: 900, height: 620 };
const RESIZED = { width: PLACED.width, height: PLACED.height };
const AT_FIRST = { width: 1280, height: 800 };

/** Electron keeps a change 200 ms after the last one, and loses one that a close follows sooner. */
const settled = ({ page }: Desktop) => page.waitForTimeout(1_000);

async function place(running: Desktop) {
  // The desktop's own first size for the window, on Wayland, would come after this one.
  await settled(running);
  await running.app.evaluate(({ BaseWindow }, to) => {
    BaseWindow.getAllWindows()[0]?.setBounds(to);
  }, PLACED);
  await expect.poll(() => size(running)).toEqual(RESIZED);
  await settled(running);
}

/**
 * Waits until the desktop has shown the page `width` wide. A window is full screen, and has its size,
 * before it has drawn so. Made to leave in between, it still draws the screen's size, and sway takes
 * that for the size the app wants.
 */
async function drawnAt({ page }: Desktop, width: number) {
  await expect(page.getByRole("heading", { name: ABSENT })).toBeVisible();
  await expect.poll(() => page.evaluate(() => innerWidth)).toBe(width);
  await page.evaluate(
    () =>
      new Promise<void>((resolve) => {
        const mark = document.createElement("p");
        mark.textContent = "Drawn";
        mark.setAttribute("elementtiming", "drawn");
        mark.style.cssText = "position: fixed; top: 0; left: 0";
        // Chromium tells of an element once the frame with it is on the screen.
        new PerformanceObserver((_shown, observer) => {
          observer.disconnect();
          mark.remove();
          resolve();
        }).observe({ type: "element" });
        document.body.append(mark);
      }),
  );
}

/** Closes the window as its person does, and waits for the app to end. */
async function close({ app }: Desktop) {
  const ended = app.waitForEvent("close");
  // By the app itself, for the reason `quit` gives.
  await app.evaluate(({ BaseWindow }) => {
    setTimeout(() => BaseWindow.getAllWindows()[0]?.close());
  });
  await ended;
}

/** Closes the window once its state is kept, and gives the file that is in. */
async function closed(running: Desktop) {
  await settled(running);
  const folder = await running.app.evaluate(({ app }) => app.getPath("userData"));
  await close(running);
  return join(folder, "Local State");
}

test("opens at the size it was closed at, start after start, and at its place on X11", async ({
  desktop,
  session,
}) => {
  const first = await desktop.launch();
  expect(await size(first)).toEqual(AT_FIRST);
  await place(first);
  await closed(first);

  // More than once, as a size rounded at a fractional scale could grow with each start.
  for (let start = 2; start <= 4; start += 1) {
    const next = await desktop.launch();
    await expect.poll(() => size(next)).toEqual(RESIZED);
    // Wayland tells no app where its window is.
    const { x, y } = (await bounds(next)) ?? {};
    expect(session === "x11" ? { x, y } : PLACED).toMatchObject({ x: PLACED.x, y: PLACED.y });
    await closed(next);
  }
});

test("opens full screen when it was closed so, and leaves that for its size from before", async ({
  desktop,
  session,
}) => {
  const first = await desktop.launch();
  await place(first);
  await setFullScreen(first, true);
  await expect.poll(() => isFullScreen(first)).toBe(true);
  await closed(first);

  const second = await desktop.launch();
  await expect.poll(() => isFullScreen(second)).toBe(true);
  const screen = await second.app.evaluate((electron) => electron.screen.getPrimaryDisplay().size);
  // The suite's X server has no window manager to give the window the screen's size.
  await drawnAt(second, session === "wayland" ? screen.width : RESIZED.width);
  await setFullScreen(second, false);
  await expect.poll(() => size(second)).toEqual(RESIZED);
  expect(await isFullScreen(second)).toBe(false);
});

test("opens whole on the screen there is when its own is gone or was larger", async ({
  desktop,
}) => {
  const first = await desktop.launch();
  await place(first);
  const file = await closed(first);
  const state = JSON.parse(readFileSync(file, "utf8"));
  // On a screen to the right of the suite's: one window that fits here, and one that is too tall.
  const larger = {
    workAreaLeft: 4_000,
    workAreaTop: 0,
    workAreaRight: 7_840,
    workAreaBottom: 2_160,
  };
  for (const { width, height } of [RESIZED, { width: 700, height: 2_000 }]) {
    const kept = { left: 5_000, top: 100, right: 5_000 + width, bottom: 100 + height };
    Object.assign(state.windowStates.bazhen, kept, larger);
    writeFileSync(file, JSON.stringify(state));

    const next = await desktop.launch();
    const screen = await next.app.evaluate(
      (electron) => electron.screen.getPrimaryDisplay().workArea,
    );
    await expect.poll(() => size(next)).toEqual({ width, height: Math.min(height, screen.height) });
    const { x = -1, y = -1 } = (await bounds(next)) ?? {};
    expect(x).toBeGreaterThanOrEqual(screen.x);
    expect(y).toBeGreaterThanOrEqual(screen.y);
    expect(x + width).toBeLessThanOrEqual(screen.x + screen.width);
    expect(y + Math.min(height, screen.height)).toBeLessThanOrEqual(screen.y + screen.height);
    await closed(next);
  }
});

test("opens as it first did when what it kept can't be read", ONCE, async ({ desktop }) => {
  for (const damaged of ["{ not JSON", '{"windowStates":{"bazhen":{"left":"far"}}}']) {
    const first = await desktop.launch();
    await place(first);
    writeFileSync(await closed(first), damaged);
    const second = await desktop.launch();
    await expect.poll(() => size(second)).toEqual(AT_FIRST);
    await closed(second);
  }
});

const onKeyboard = { tag: "@keyboard" };
test(
  "gives the page the keys as it opens, and again once back",
  onKeyboard,
  async ({ desktop }) => {
    const { origin } = await serve();
    const running = await desktop.launch(origin);
    const { app, page } = running;
    // Playwright tells a page it has the focus whatever the window does, so main is asked.
    const hasKeys = () =>
      app.evaluate(({ webContents }) => webContents.fromId(1)?.isFocused() ?? false);
    await expect.poll(hasKeys).toBe(true);
    await page.getByRole("textbox", { name: "Terminal" }).focus();
    await app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.hide());
    await expect.poll(hasKeys).toBe(false);
    expect(desktop.again().status).toBe(0);
    await expect.poll(hasKeys).toBe(true);
    expect(await page.evaluate(() => document.activeElement?.tagName)).toBe("TEXTAREA");
  },
);

test("goes by the title of its page", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  const { app, page } = running;
  await page.evaluate(() => {
    document.title = "(2) Bazhen";
  });
  await expect
    .poll(() => app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.getTitle()))
    .toBe("(2) Bazhen");
});

test("fills with its page, also at another size", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  const { app, page } = running;
  await place(running);
  await expect
    .poll(() => page.evaluate(() => ({ width: innerWidth, height: innerHeight })))
    .toEqual(
      await app.evaluate(({ BaseWindow }) => {
        const { width, height } = BaseWindow.getAllWindows()[0]?.getContentBounds() ?? {};
        return { width, height };
      }),
    );
});

test("puts the count in the page's title on its icon, and takes it off", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  await running.page.evaluate(() => {
    document.title = "(2) Bazhen";
  });
  await expect.poll(running.counts).toEqual([2]);
  await running.page.evaluate(() => {
    document.title = "Bazhen";
  });
  await expect.poll(running.counts).toEqual([2, 0]);
});

test("says when Bazhen isn't running, and opens it once it is", async ({ desktop }) => {
  const { page } = await desktop.launch();
  await expect(page.getByRole("heading", { name: ABSENT })).toBeVisible();
  await expect(page.getByText("bazhen start", { exact: true })).toBeVisible();

  const { origin } = await serve();
  await desktop.daemon(origin);
  await expect(page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
  expect(await page.evaluate(() => history.length)).toBe(1);
});

test(
  "opens nothing that answers on Bazhen's usual port but isn't it",
  ONCE,
  async ({ desktop }) => {
    const other = await serve({ port: 6226 });
    const { page } = await desktop.launch();
    await expect(page.getByRole("heading", { name: ABSENT })).toBeVisible();
    // Time for the app to look twice more.
    await page.waitForTimeout(5_000);
    await expect(page.getByRole("heading", { name: ABSENT })).toBeVisible();
    expect(other.asked).toEqual([]);
  },
);

test("goes along when Bazhen comes back on another port, to where it was", async ({ desktop }) => {
  const [before, after] = [await serve(), await serve()];
  const { page } = await desktop.launch(before.origin);
  await expect(page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
  await page.evaluate(() => history.pushState(null, "", "/tasks?of=me"));
  await desktop.stopDaemon();
  await desktop.daemon(after.origin);
  await expect(page).toHaveURL(`${after.origin}/tasks?of=me`);
});

test("takes the page away once Bazhen stays gone", ONCE, async ({ desktop }) => {
  const { origin } = await serve();
  const { page } = await desktop.launch(origin);
  await expect(page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
  await desktop.stopDaemon();
  await expect(page.getByRole("heading", { name: ABSENT })).toBeVisible({ timeout: 20_000 });
});

test("says when Bazhen is too old to tell where its page is", async ({ desktop }) => {
  const { page } = await desktop.launch("older");
  await expect(
    page.getByRole("heading", { name: "Bazhen on this computer is older than this app." }),
  ).toBeVisible();
});

test("opens a Bazhen one version newer, and says that the app is older once one two newer runs", async ({
  desktop,
}) => {
  const { origin } = await serve();
  const standing = { name: "Stand-in" };
  await desktop.daemon(origin, VERSION + 1);
  const { page } = await desktop.launch();
  await expect(page.getByRole("heading", standing)).toBeVisible();
  await desktop.stopDaemon();
  await desktop.daemon(origin, VERSION + 2);
  const older = { name: "This app is older than Bazhen on this computer." };
  await expect(page.getByRole("heading", older)).toBeVisible();
  await expect(page.getByText("Update the app.", { exact: true })).toBeVisible();
  await desktop.stopDaemon();
  await desktop.daemon(origin, VERSION);
  await expect(page.getByRole("heading", standing)).toBeVisible();
});

test(
  "opens a page again that stopped, and lets the notice stand when it stops again",
  ONCE,
  async ({ desktop }) => {
    const { origin } = await serve();
    const { app, page } = await desktop.launch(origin);
    await expect(page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
    // Told by main, as a page whose process is ending answers only once it has ended.
    await app.evaluate(({ webContents }) => {
      globalThis.went = [];
      globalThis.ended = 0;
      const shown = webContents.fromId(1);
      shown?.on("did-navigate", (_event, url) => {
        globalThis.went.push(decodeURIComponent(url));
      });
      shown?.on("render-process-gone", () => {
        globalThis.ended += 1;
      });
    });
    /** Where the window went last: a notice by its heading, a page by its address. */
    const last = async () => {
      const shown = (await app.evaluate(() => globalThis.went)).at(-1) ?? "nowhere";
      return /<h1>(.*)<\/h1>/.exec(shown)?.[1] ?? shown;
    };
    const ended = () => app.evaluate(() => globalThis.ended);
    // Chromium's own page for this: the process exits. A crash waits on the system's crash handler.
    const kill = () =>
      app.evaluate(({ webContents }) => {
        webContents
          .getAllWebContents()[0]
          ?.loadURL("chrome://kill")
          .catch(() => undefined);
      });
    // Again if the process didn't end: one sent just as the page came once never reached its process,
    // on GitHub, and why isn't known. One sent as another load takes the page's place gets lost too.
    // Not soon, or one that was only slow would be followed by one for the page opened again.
    const stop = async () => {
      const before = await ended();
      await expect(async () => {
        await kill();
        await expect.poll(ended, { timeout: 5_000 }).toBeGreaterThan(before);
      }).toPass({ timeout: 20_000 });
    };
    await stop();
    await expect.poll(last).toBe(`${origin}/`);
    await stop();
    await expect.poll(last).toBe("Bazhen's page keeps stopping.");
    // Time for the app to look twice more.
    await new Promise((resolve) => setTimeout(resolve, 5_000));
    expect(await last()).toBe("Bazhen's page keeps stopping.");
  },
);

test("brings the running window up when it is started again", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  await running.app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.hide());
  expect(await isShown(running)).toBe(false);
  expect(desktop.again().status).toBe(0);
  await expect.poll(() => isShown(running)).toBe(true);
  expect(running.app.windows()).toHaveLength(1);
});

test("tells its page it is out of sight once its window hides, and still lets it notify", async ({
  desktop,
}) => {
  const server = await serve();
  server.adds(`<script>
    const tell = () => fetch("/is-" + document.visibilityState + "-" + Notification.permission);
    document.addEventListener("visibilitychange", tell);
    tell();
  </script>`);
  await desktop.daemon(server.origin);
  const { hide } = desktop.alone();
  const told = () => server.asked.filter((path) => path.startsWith("/is-")).at(-1);
  await expect.poll(told).toBe("/is-visible-granted");
  hide();
  await expect.poll(told).toBe("/is-hidden-granted");
});

test("comes up when a notification takes its page to Needs you", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  await running.app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.hide());
  await running.page.evaluate(() => history.pushState(null, "", "/tasks"));
  expect(await isShown(running)).toBe(false);
  await running.page.evaluate(() => history.pushState(null, "", "/needs-you"));
  await expect.poll(() => isShown(running)).toBe(true);
});

test("quits when its window closes, whatever the page says", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  const { page } = running;
  await page.getByRole("textbox", { name: "Terminal" }).click();
  await page.evaluate(() =>
    addEventListener("beforeunload", (event) => {
      event.preventDefault();
    }),
  );
  await close(running);
});

test("runs as installed, in Chromium's sandbox, from the entry a launcher reads", async ({
  desktop,
}) => {
  const share = desktop.installer("install");
  const entry = join(share, "applications", "dev.bazhen.app.desktop");
  const [, program = ""] = /^Exec="(.*)"$/m.exec(readFileSync(entry, "utf8")) ?? [];
  const { origin } = await serve();
  const running = await desktop.launch(origin, program);
  await expect(running.page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
  // The page has the desktop's keys by the name its engine goes by.
  expect(await running.page.evaluate(() => navigator.userAgent)).toMatch(/\bElectron\//);
  await expectSandboxed(running);
  await quit(running.app);
  desktop.installer("remove");
  expect([existsSync(entry), existsSync(program)]).toEqual([false, false]);
});
