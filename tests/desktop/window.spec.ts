import { readFileSync } from "node:fs";
import { type Desktop, type StandIn, expect, standIn, test } from "./desktop.ts";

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
  app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.isVisible() ?? false);

/** How many seccomp filters hold the process `pid`. */
const filters = (pid: number) =>
  Number(/^Seccomp_filters:\s*(\d+)$/m.exec(readFileSync(`/proc/${pid}/status`, "utf8"))?.[1]);

const ABSENT = "Bazhen isn't running on this computer.";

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

test("keeps the page in Chromium's sandbox", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  const main = running.app.process();
  expect(main.spawnargs).not.toContain("--no-sandbox");
  expect(filters(await running.pagePid())).toBeGreaterThan(filters(main.pid ?? 0));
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
  await expect
    .poll(() => page.evaluate(() => window.devicePixelRatio))
    .toBe({ x11: 1, wayland: 1.5 }[session]);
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
    "Control+Shift+T",
    "Control+Shift+W",
    "Alt+f",
    "F11",
  ];
  for (const chord of chords) await page.keyboard.press(chord);
  expect(await page.evaluate(() => globalThis.keys)).toEqual(chords);
  expect([page.url(), running.app.windows().length]).toEqual([`${origin}/`, 1]);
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

test("opens nothing that answers on Bazhen's usual port but isn't it", async ({ desktop }) => {
  const other = await serve({ port: 7900 });
  const { page } = await desktop.launch();
  await expect(page.getByRole("heading", { name: ABSENT })).toBeVisible();
  // Time for the app to look twice more.
  await page.waitForTimeout(5_000);
  await expect(page.getByRole("heading", { name: ABSENT })).toBeVisible();
  expect(other.asked).toEqual([]);
});

test("goes along when Bazhen comes back on another port, to where it was", async ({ desktop }) => {
  const [before, after] = [await serve(), await serve()];
  const { page } = await desktop.launch(before.origin);
  await expect(page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
  await page.evaluate(() => history.pushState(null, "", "/tasks?of=me"));
  await desktop.stopDaemon();
  await desktop.daemon(after.origin);
  await expect(page).toHaveURL(`${after.origin}/tasks?of=me`);
});

test("takes the page away once Bazhen stays gone", async ({ desktop }) => {
  const { origin } = await serve();
  const { page } = await desktop.launch(origin);
  await expect(page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
  await desktop.stopDaemon();
  await expect(page.getByRole("heading", { name: ABSENT })).toBeVisible({ timeout: 20_000 });
});

test("says when Bazhen is too old to tell where its page is", async ({ desktop }) => {
  const { page } = await desktop.launch("older");
  await expect(
    page.getByRole("heading", { name: "Bazhen on this computer is too old for this window." }),
  ).toBeVisible();
});

test("lets the notice stand when the page keeps stopping", async ({ desktop }) => {
  const { origin } = await serve();
  const { app, page } = await desktop.launch(origin);
  await expect(page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
  // Of the window, as Playwright's page ends with its process. While it ends, it has none.
  const heading = () =>
    app
      .evaluate(({ BrowserWindow }) =>
        BrowserWindow.getAllWindows()[0]?.webContents.executeJavaScript(
          "document.querySelector('h1').innerText",
        ),
      )
      .catch(() => "none");
  const crash = () =>
    app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows()[0]?.webContents.forcefullyCrashRenderer(),
    );
  const says = (what: string) => expect.poll(heading, { intervals: [100] }).toBe(what);
  await crash();
  await says("Bazhen's page stopped working.");
  await says("Stand-in");
  await crash();
  await says("Bazhen's page keeps stopping.");
  // Time for the app to look twice more.
  await new Promise((resolve) => setTimeout(resolve, 5_000));
  expect(await heading()).toBe("Bazhen's page keeps stopping.");
});

test("brings the running window up when it is started again", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  await running.app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.hide());
  expect(await isShown(running)).toBe(false);
  expect(desktop.again().status).toBe(0);
  await expect.poll(() => isShown(running)).toBe(true);
  expect(running.app.windows()).toHaveLength(1);
});

test("comes up when a notification takes its page to Needs you", async ({ desktop }) => {
  const { origin } = await serve();
  const running = await desktop.launch(origin);
  await running.app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.hide());
  await running.page.evaluate(() => history.pushState(null, "", "/tasks"));
  expect(await isShown(running)).toBe(false);
  await running.page.evaluate(() => history.pushState(null, "", "/needs-you"));
  await expect.poll(() => isShown(running)).toBe(true);
});

test("quits when its window closes, whatever the page says", async ({ desktop }) => {
  const { origin } = await serve();
  const { app, page } = await desktop.launch(origin);
  await page.getByRole("textbox", { name: "Terminal" }).click();
  await page.evaluate(() =>
    addEventListener("beforeunload", (event) => {
      event.preventDefault();
    }),
  );
  const ended = app.waitForEvent("close");
  await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.close());
  await ended;
});
