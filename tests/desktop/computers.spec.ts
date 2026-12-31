import { chmodSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";
import type { ElectronApplication, Locator, Page } from "@playwright/test";
import {
  APP,
  type Desktop,
  type Launcher,
  ONCE,
  type StandIn,
  VERSION,
  barInSight,
  boxes,
  expect,
  pick,
  quit,
  standIn,
  test,
} from "./desktop.ts";

const ID = `host_${"1".repeat(32)}`;
const MAC_ID = `host_${"2".repeat(32)}`;
const PASS = "pass-of-the-dev-box-0123456789";
/** How wide the strip is, as `apps/electron/src/strip.ts` has it. */
const STRIP_WIDTH = 66;

const servers: StandIn[] = [];
test.afterEach(async () => {
  for (const server of servers.splice(0)) await server.close();
});
const serve = async () => {
  const server = await standIn();
  servers.push(server);
  return server;
};
const portOf = ({ origin }: StandIn) => Number(new URL(origin).port);

/** What `look` finds, once it finds something. */
async function found<T>(look: () => Promise<T | null> | T | null, timeout = 5_000): Promise<T> {
  let seen: T | null = null;
  await expect
    .poll(
      async () => {
        seen = await look();
        return seen !== null;
      },
      { timeout },
    )
    .toBe(true);
  if (seen === null) throw new Error("it was there, and is gone");
  return seen;
}

/**
 * What `read` finds in `page`, or null while the page leaves one document for the next, as one just
 * added does: nothing can be read in it then.
 */
const readIn = <T>(page: Page, read: () => T): Promise<T | null> =>
  page.evaluate(read).catch((error: unknown) => {
    if (String(error).includes("Execution context was destroyed")) return null;
    throw error;
  });

/** In the address of the app's strip of computers, which holds the whole page. */
const STRIP = encodeURIComponent("<title>Computers</title>");
/** The strip, found with no page asked for anything: one in an endless loop would never answer. */
const strip = (app: ElectronApplication) =>
  found(() => app.windows().find((page) => page.url().includes(STRIP)) ?? null);
/** The page of a Bazhen that the app gives its bridge, or the first of those it doesn't. */
const bridged = ({ app }: Desktop, has: boolean) =>
  found(async () => {
    for (const page of app.windows()) {
      if (!page.url().startsWith("http://127.0.0.1")) continue;
      if ((await readIn(page, () => "bazhenDesktop" in globalThis)) === has) return page;
    }
    return null;
  });
/** Another computer's page. */
const otherPage = (running: Desktop) => bridged(running, false);
/** This computer's page, which alone may ask the app for anything. */
const homePage = (running: Desktop) => bridged(running, true);
/** Whether the window shows `page`. Asked of the window, as Playwright has every page say it is seen. */
const isSeen = ({ app }: Desktop, page: Page) =>
  app.evaluate(({ BaseWindow, WebContentsView }, url) => {
    const panes = BaseWindow.getAllWindows()[0]?.contentView.children ?? [];
    return panes.some(
      (pane) =>
        pane.getVisible() &&
        pane.children.some(
          (view) => view instanceof WebContentsView && view.webContents.getURL() === url,
        ),
    );
  }, page.url());

// The app stops the navigation of each link pressed below, and Playwright's locators would wait for
// it ever after. So the pages are read by scripts, and pressed where they show what is pressed.

/**
 * Waits until `page` has drawn. Until then the browser drops each key and click in it, though it is
 * loaded, and lets only the mouse's moves through, so a hover doesn't show that it takes a press.
 */
const untilDrawn = (page: { evaluate(look: () => boolean): Promise<boolean> }) =>
  expect
    .poll(() =>
      page.evaluate(() => performance.getEntriesByName("first-contentful-paint").length > 0),
    )
    .toBe(true);

/** Presses what is named `name` in `page`, as a mouse does. */
async function press(page: Page, name: string, button: "left" | "right" = "left") {
  const at = await found(() =>
    page.evaluate((wanted) => {
      const all = [...document.querySelectorAll<HTMLElement>("a, button, input")];
      const named = all.find((one) =>
        [
          one.getAttribute("aria-label"),
          one instanceof HTMLInputElement ? one.labels?.[0]?.textContent : null,
          one.querySelector("span")?.textContent,
          one.textContent,
        ].includes(wanted),
      );
      const box = named?.getBoundingClientRect();
      return box === undefined ? null : [box.x + box.width / 2, box.y + box.height / 2];
    }, name),
  );
  const [x = 0, y = 0] = at;
  await untilDrawn(page);
  await expect
    .poll(async () => {
      await page.mouse.move(x, y);
      return page.evaluate(
        ([left = 0, top = 0]) => document.elementFromPoint(left, top)?.matches(":hover") ?? false,
        [x, y],
      );
    })
    .toBe(true);
  await page.mouse.click(x, y, { button });
}
/** The texts of what `selector` finds. */
const texts = (page: Page, selector: string) =>
  page.evaluate(
    (find) => [...document.querySelectorAll(find)].map((one) => one.textContent),
    selector,
  );
/** What the strip says of the computer after this one. */
const secondTitle = async (app: ElectronApplication) => {
  const page = await strip(app);
  return page.evaluate(() => document.querySelectorAll("nav a")[1]?.getAttribute("title"));
};

/** Whose page has the keyboard. Asked of main, as Playwright has every page say it has it. */
const keyboardIn = (app: ElectronApplication) =>
  app.evaluate(({ webContents }) => {
    const at = webContents.getFocusedWebContents();
    if (at === null) return "none";
    if (at.getURL().startsWith("data:")) return "the app's own";
    return at.id === 1 ? "this computer's" : "another's";
  });
/**
 * Has the test stand in for the person where the system draws a menu and a question: it takes what
 * begins with `item` in the one, and says yes to the other.
 */
const saysYes = (app: ElectronApplication, item = "Remove") =>
  app.evaluate(({ dialog, Menu }, wanted) => {
    dialog.showMessageBox = () => Promise.resolve({ response: 1, checkboxChecked: false });
    const build = Menu.buildFromTemplate.bind(Menu);
    Menu.buildFromTemplate = (items) => {
      const menu = build(items);
      menu.popup = () => menu.items.find(({ label }) => label.startsWith(wanted))?.click();
      return menu;
    };
  }, item);
/** The page of the app's own that says `heading`, once there is one. */
const noticeOf = (app: ElectronApplication, heading: string, timeout?: number) =>
  found(async () => {
    for (const page of app.windows()) {
      // A page on its way to another can't be read, and is looked at again.
      const [says] = await texts(page, "h1").catch(() => []);
      if (says === heading) return page;
    }
    return null;
  }, timeout);
/** Asks the app from this computer's page to add the computer at `destination`; gives its answer. */
const add = async (running: Desktop, destination = "my-dev-box", name: string | null = null) =>
  (await homePage(running)).evaluate(([to, as]) => globalThis.bazhenDesktop?.add(to, as), [
    destination,
    name,
  ] as const);
/** Asks it to change the dev box; gives its answer. */
const edit = async (running: Desktop, name: string, destination = "my-dev-box") =>
  (await homePage(running)).evaluate(([id, as, to]) => globalThis.bazhenDesktop?.edit(id, as, to), [
    ID,
    name,
    destination,
  ] as const);
const DONE = { kind: "done" };
const refusal = (why: string) => ({ kind: "refused", why });
/** Whether the app gave `at` its bridge. */
const has = (at: Page) => at.evaluate(() => "bazhenDesktop" in globalThis);
/** What the app told this computer's page last of the others. */
const told = async (running: Desktop) =>
  (await homePage(running)).evaluate(() =>
    globalThis.computers?.others.map(({ name, isAway }) => (isAway ? `${name}, away` : name)),
  );
/** The dialogs it asked that page to open so far. */
const openings = async (running: Desktop) =>
  readIn(await homePage(running), () => globalThis.openings);
/** Adds a second computer, called Mac, with this computer's page before the person. */
async function addMac(desktop: Launcher, running: Desktop) {
  const mac = await serve();
  mac.admit(PASS);
  desktop.other("my-mac", { daemonId: MAC_ID, port: portOf(mac), pass: PASS, name: "Mac" });
  await press(await strip(running.app), "PC");
  expect(await add(running, "my-mac")).toEqual(DONE);
  await expect
    .poll(async () => texts(await strip(running.app), "nav a span"))
    .toEqual(["PC", "dev box", "Mac"]);
}
const keptIn = (desktop: Launcher) => join(desktop.data, "computers.json");

const isGone = (error: unknown) =>
  error instanceof Error && "code" in error && error.code === "ENOENT";

/**
 * Reads every file under `folder`, and all of them anew when one is gone before it is read: it may
 * have been given another's name. Gives back the files of the last list, each of which was read,
 * and those that held `words` at any time.
 */
function readAll(folder: string, words: string) {
  const holding = new Set<string>();
  const gone: string[] = [];
  while (gone.length < 20) {
    try {
      const files = readdirSync(folder, { recursive: true, withFileTypes: true })
        .filter((entry) => entry.isFile())
        .map((entry) => join(entry.parentPath, entry.name));
      const missed = files.filter((file) => {
        try {
          if (readFileSync(file).includes(words)) holding.add(file);
          return false;
        } catch (error) {
          if (isGone(error)) return true;
          throw error;
        }
      });
      if (missed.length === 0) return { files, holding: [...holding] };
      gone.push(missed.join(", "));
    } catch (error) {
      // A folder can go while its files are listed.
      if (!isGone(error)) throw error;
      gone.push(String(error));
    }
  }
  throw new Error(`files went away each time they were read:\n${gone.join("\n")}`);
}

/** The app on this computer's page, with a dev box that ssh reaches. */
async function beside(
  desktop: Launcher,
  more: { name?: string; takes?: number; v?: number } = { name: "dev box" },
) {
  const [here, there] = [await serve(), await serve()];
  there.admit(PASS);
  desktop.other("my-dev-box", { daemonId: ID, port: portOf(there), pass: PASS, ...more });
  const running = await desktop.launch(here.origin);
  return { here, there, running };
}

test("adds a computer over ssh and shows its page, with a strip to switch", async ({ desktop }) => {
  const { there, running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  const tiles = await strip(app);
  await expect.poll(() => texts(tiles, "nav a")).toEqual(["PCPC", "Ddev box", "+"]);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  expect(await isSeen(running, page)).toBe(false);
  // The app says who it is by this computer's name, and shows the pass to that Bazhen alone.
  expect(JSON.parse(desktop.toldOthers().split("\n")[0] ?? "")).toMatchObject({ v: 1, name: "PC" });
  expect(await other.evaluate(async () => (await fetch("/v1/state")).status)).toBe(200);
  expect(there.shown.at(-1)).toBe(`Bearer ${PASS}`);

  await press(tiles, "PC");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  expect(await isSeen(running, other)).toBe(false);
});

test(
  "gives each page all that the strip leaves of the window, as either changes",
  ONCE,
  async ({ desktop }) => {
    const { running } = await beside(desktop);
    const { app, page } = running;
    /** What of the window is beside the page, and below it. */
    const beyond = async (at: Page) => {
      const [width = 0, height = 0] = await app.evaluate(
        ({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.getContentSize() ?? [],
      );
      const its = await at.evaluate(() => [innerWidth, innerHeight]);
      return [width - (its[0] ?? 0), height - (its[1] ?? 0)];
    };
    const resize = (width: number, height: number) =>
      app.evaluate(
        ({ BaseWindow }, [w = 0, h = 0]) => BaseWindow.getAllWindows()[0]?.setContentSize(w, h),
        [width, height],
      );
    await expect.poll(() => beyond(page)).toEqual([0, 0]);
    await add(running);
    const other = await otherPage(running);
    await expect.poll(() => isSeen(running, other)).toBe(true);
    await expect.poll(() => beyond(other)).toEqual([STRIP_WIDTH, 0]);
    await resize(900, 620);
    await expect.poll(() => other.evaluate(() => innerHeight)).toBe(620);
    expect(await beyond(other)).toEqual([STRIP_WIDTH, 0]);
    await press(await strip(app), "PC");
    await expect.poll(() => beyond(page)).toEqual([STRIP_WIDTH, 0]);
    await saysYes(app);
    await press(await strip(app), "dev box", "right");
    await expect.poll(() => beyond(page)).toEqual([0, 0]);
  },
);

test(
  "draws the bar that finds words over another computer's page alone, and leaves nothing of either",
  ONCE,
  async ({ desktop }) => {
    const { there, running } = await beside(desktop);
    there.adds(`<script>
    let tell = null;
    addEventListener("bazhen-find", ({ detail }) => {
      if (detail.is === "wait") tell = detail.tell;
    });
    window.tells = async (what) => {
      while (tell === null) await new Promise((next) => setTimeout(next, 10));
      tell(what);
    };
  </script>`);
    const { app, page } = running;
    await add(running);
    const other = await otherPage(running);
    await expect.poll(() => isSeen(running, other)).toBe(true);
    await expect.poll(() => keyboardIn(app)).toBe("another's");
    await other.evaluate(() => globalThis.tells({ is: "open", x: 200, y: 20, width: 364 }));
    await expect.poll(() => barInSight(running)).toBeGreaterThan(0.9);

    await press(await strip(app), "PC");
    await expect.poll(() => isSeen(running, page)).toBe(true);
    await expect.poll(() => barInSight(running)).toBeLessThan(0.5);
    await press(await strip(app), "dev box");
    await expect.poll(() => barInSight(running)).toBeGreaterThan(0.9);

    await saysYes(app);
    await press(await strip(app), "dev box", "right");
    // This computer's page and the strip, in the window and in all.
    const left = () =>
      app.evaluate(({ BaseWindow, webContents }) => [
        BaseWindow.getAllWindows()[0]?.contentView.children.length,
        webContents.getAllWebContents().length,
      ]);
    await expect.poll(left).toEqual([2, 2]);
  },
);

test("keeps the pass out of every file", async ({ desktop }) => {
  const { running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await other.evaluate(async () => (await fetch("/v1/state")).status);
  const { files, holding } = readAll(desktop.data, PASS);
  expect(files).toContain(keptIn(desktop));
  const others = join(desktop.data, "Partitions", ID);
  expect(files.filter((file) => file.startsWith(others))).not.toEqual([]);
  expect(holding).toEqual([]);
});

test("asks for a name only where that computer has none", async ({ desktop }) => {
  const { running } = await beside(desktop, {});
  expect(await add(running)).toEqual({ kind: "unnamed", name: "my-dev-box" });
  expect(await add(running, "my-dev-box", "<b>box</b>")).toEqual(DONE);
  await otherPage(running);
  const tiles = await strip(running.app);
  await expect.poll(() => texts(tiles, "nav a")).toEqual(["PCPC", "<<b>box</b>", "+"]);
});

test("says why a computer isn't added, and takes no address that ssh would read as an option", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  expect(await add(running, "nowhere")).toEqual(
    refusal("ssh: Could not resolve hostname nowhere: Name or service not known"),
  );
  for (const option of ["-oProxyCommand=true", "a b", ""]) {
    expect(await add(running, option)).toEqual(
      refusal("ssh takes no such name. Try it in a terminal first."),
    );
  }
  expect(await add(running)).toEqual(DONE);
  await otherPage(running);
  expect(await add(running)).toEqual(refusal("That is dev box, which is here already."));
});

test("gives a try up once the page asks, and adds nothing when ssh answers after all", async ({
  desktop,
}) => {
  const { running } = await beside(desktop, { name: "dev box", takes: 500 });
  const answer = await running.page.evaluate(() => {
    const asked = globalThis.bazhenDesktop?.add("my-dev-box", null);
    void globalThis.bazhenDesktop?.giveUp();
    return asked;
  });
  expect(answer).toEqual({ kind: "given_up" });
  await running.page.waitForTimeout(700);
  expect(await told(running)).toEqual([]);
});

test("has this computer's page open what the person asks for in the strip", async ({ desktop }) => {
  const { running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  await press(await strip(app), "Add a computer");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  await expect.poll(() => openings(running)).toEqual([{ what: "add" }]);
  await press(await strip(app), "dev box");
  await saysYes(app, "Edit");
  await press(await strip(app), "dev box", "right");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  await expect.poll(() => openings(running)).toEqual([{ what: "add" }, { what: "edit", id: ID }]);
});

test("takes no link of the app's own from this computer's page either", async ({ desktop }) => {
  const { running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  const other = await otherPage(running);
  await press(await strip(app), "PC");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  const at = page.url();
  for (const link of ["add", "manage", `show?whom=${ID}`, `edit?whom=${ID}`]) {
    await page.evaluate((to) => {
      location.href = `bazhen-app:${to}`;
    }, link);
    await page.waitForTimeout(200);
  }
  expect([await isSeen(running, page), await isSeen(running, other)]).toEqual([true, false]);
  expect([page.url(), await openings(running), await running.opened()]).toEqual([at, [], []]);
});

test(
  "opens it once Bazhen on this computer runs, and not after the person went on",
  ONCE,
  async ({ desktop }) => {
    const { here, running } = await beside(desktop);
    await add(running);
    await otherPage(running);
    await quit(running.app);
    await desktop.stopDaemon();

    const second = await desktop.launch();
    const tiles = await strip(second.app);
    // By its host's name, as no Bazhen says another.
    const [thisOne = ""] = await texts(tiles, "nav a span");
    await press(tiles, thisOne);
    const notice = await noticeOf(second.app, "Bazhen isn't running on this computer.");
    const WAITS = "Computers are added and edited in its Settings.";
    expect(await texts(notice, "p")).not.toContain(WAITS);
    await press(tiles, "Add a computer");
    // The notice is loaded anew to say so.
    await expect.poll(() => texts(notice, "p").catch(() => [])).toContain(WAITS);
    await press(tiles, "dev box");
    await press(tiles, thisOne);
    await desktop.daemon(here.origin);
    await expect.poll(() => openings(second)).toEqual([]);
    await second.page.waitForTimeout(300);
    expect(await openings(second)).toEqual([]);

    await desktop.stopDaemon();
    // The page that was open stays for ten seconds.
    await noticeOf(second.app, "Bazhen isn't running on this computer.", 20_000);
    await press(tiles, "Add a computer");
    await desktop.daemon(here.origin);
    await expect.poll(() => openings(second)).toEqual([{ what: "add" }]);
  },
);

test("says that Bazhen here is older where its page opens no dialog", async ({ desktop }) => {
  const { here, running } = await beside(desktop);
  await add(running);
  await otherPage(running);
  await quit(running.app);
  here.ages();
  const { app } = await desktop.launch();
  await app.evaluate(({ dialog }) => {
    globalThis.went = [];
    dialog.showMessageBox = (_window: unknown, options?: { message: string }) => {
      globalThis.went.push(options?.message ?? "");
      return Promise.resolve({ response: 0, checkboxChecked: false });
    };
  });
  await press(await strip(app), "Add a computer");
  await expect
    .poll(() => app.evaluate(() => globalThis.went))
    .toEqual(["Bazhen on this computer is older than this app."]);
});

test("gives no page but this computer's own a way to ask it or to hear of the others", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  const other = await otherPage(running);
  const seen = [await has(page), await has(other)];
  await other.reload();
  seen.push(await has(other));
  // A file shown in a frame of this computer's page is none of its own either.
  for (const frame of page.frames().slice(1)) {
    seen.push(await frame.evaluate(() => "bazhenDesktop" in globalThis));
  }
  expect(seen).toEqual([true, false, false, false]);

  await app.evaluate(({ webContents }) => {
    globalThis.went = [];
    const frames = Object.getPrototypeOf(webContents.fromId(1)?.mainFrame);
    const send = frames.send;
    frames.send = function sent(this: { url: string }, ...what: unknown[]) {
      globalThis.went.push(this.url);
      return Reflect.apply(send, this, what);
    };
  });
  await addMac(desktop, running);
  await edit(running, "basement");
  await expect.poll(() => told(running)).toEqual(["basement", "Mac"]);
  const went = await app.evaluate(() => [...new Set(globalThis.went)]);
  expect(went).toEqual([page.url()]);
});

test("tells this computer's page its own version", async ({ desktop }) => {
  const { origin } = await serve();
  const { page } = await desktop.launch(origin);
  await expect(page.getByRole("heading", { name: "Stand-in" })).toBeVisible();
  const said = await page.evaluate(() => globalThis.bazhenDesktop?.appVersion());
  expect(readFileSync(join(APP, "package.json"), "utf8")).toContain(`"version": "${said}"`);
});

test("answers no page that got hold of its bridge, and changes nothing for it", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop);
  await add(running);
  await otherPage(running);
  const before = readFileSync(keptIn(desktop), "utf8");
  // As if the app had given it to another computer's page.
  const answers = await running.app.evaluate(
    async ({ app, BrowserWindow }, [url, id]) => {
      const window = new BrowserWindow({
        show: false,
        webPreferences: { preload: `${app.getAppPath()}/dist/preload.cjs`, sandbox: true },
      });
      await window.loadURL(url);
      const said: unknown = await window.webContents.executeJavaScript(`Promise.all([
        bazhenDesktop.appVersion(),
        bazhenDesktop.add("my-dev-box", null),
        bazhenDesktop.edit("${id}", "mine", "my-dev-box"),
        bazhenDesktop.move("${id}", 0),
        bazhenDesktop.remove("${id}"),
      ].map((one) => one.then(() => "answered", () => "refused")))
        .then((all) => [...all, String(window.computers)])`);
      window.destroy();
      return said;
    },
    [there.origin, ID] as const,
  );
  expect(answers).toEqual([...Array<string>(5).fill("refused"), "undefined"]);
  expect(readFileSync(keptIn(desktop), "utf8")).toBe(before);
});

test("lets another computer's page reach nothing but its own address", async ({ desktop }) => {
  const { here, running } = await beside(desktop);
  const watched = await serve();
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  const before = here.asked.length;
  const got = await other.evaluate(
    async ([origin = "", home = ""]) => {
      const tries = [origin, home].flatMap((at) => [
        fetch(at, { mode: "no-cors" }).then(
          () => "reached",
          () => "stopped",
        ),
        new Promise((resolve) => {
          const image = new Image();
          image.addEventListener("load", () => resolve("reached"));
          image.addEventListener("error", () => resolve("stopped"));
          image.src = `${at}/x.png`;
        }),
        new Promise((resolve) => {
          const socket = new WebSocket(at.replace("http", "ws"));
          socket.addEventListener("open", () => resolve("reached"));
          socket.addEventListener("error", () => resolve("stopped"));
        }),
      ]);
      for (const rel of ["prefetch", "preconnect", "dns-prefetch", "preload"]) {
        const link = Object.assign(document.createElement("link"), {
          rel,
          href: `${origin}/${rel}`,
        });
        document.head.append(link);
      }
      const frame = document.createElement("iframe");
      frame.src = `${origin}/frame`;
      document.body.append(frame);
      return Promise.all(tries);
    },
    [watched.origin, here.origin],
  );
  expect(got).toEqual(Array.from({ length: 6 }, () => "stopped"));
  // The app takes no link of its own from it, and opens no browser while it isn't seen.
  await press(other, "Add a computer");
  await press(other, "Manage computers");
  await other.waitForTimeout(500);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  await press(await strip(running.app), "PC");
  await expect.poll(() => isSeen(running, other)).toBe(false);
  await other.evaluate(() => {
    location.href = "https://example.com/";
  });
  await running.page.waitForTimeout(500);
  expect([watched.asked, here.asked.length - before, await running.opened()]).toEqual([[], 0, []]);
});

test("puts no dialog and no download of another computer's page over the one shown", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop);
  await add(running);
  await otherPage(running);
  await quit(running.app);
  // It goes on past each dialog only once that is answered, and here is no one to do so.
  there.adds(`<script>
    fetch("/came");
    const said = [confirm("a"), alert("b")];
    const file = URL.createObjectURL(new Blob(["x"]));
    Object.assign(document.createElement("a"), { href: file, download: "x.txt" }).click();
    fetch("/went-on/" + said.join());
  </script>`);
  const { downloads } = desktop.alone();
  await expect.poll(() => there.asked, { timeout: 15_000 }).toContain("/came");
  await expect.poll(() => there.asked.at(-1)).toBe("/went-on/false,");
  await expect.poll(downloads).toEqual(["refused"]);
});

test("opens the browser for another computer's page once for a press, and never without", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  await other.evaluate(() => {
    const button = Object.assign(document.createElement("button"), { textContent: "Twice" });
    button.addEventListener("click", () => {
      window.open("https://example.com/first");
      location.href = "https://example.com/second";
    });
    document.body.append(button);
    location.href = "https://example.com/unasked";
  });
  await other.waitForTimeout(500);
  expect(await running.opened()).toEqual([]);
  await press(other, "Twice");
  await expect.poll(running.opened).toHaveLength(1);
  await other.waitForTimeout(500);
  expect(await running.opened()).toHaveLength(1);
});

/** Has `page` hold `html` in a frame with `sandbox`, which Chromium runs in a process of its own. */
async function framedIn(page: Page, sandbox: string, html: string) {
  await page.evaluate(
    ([may = "", srcdoc = ""]) => {
      const frame = Object.assign(document.createElement("iframe"), { title: "A page", srcdoc });
      frame.setAttribute("sandbox", may);
      document.body.append(frame);
    },
    [sandbox, html],
  );
  return page.frameLocator('iframe[title="A page"]');
}
/** Presses `one`, which is in a frame of `page`, as a mouse does. */
async function pressIn(page: Page, one: Locator, button: "left" | "middle" = "left") {
  const box = await found(() => one.boundingBox());
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await untilDrawn(page);
  // The frame's own page, which draws by itself.
  await untilDrawn(one);
  await expect
    .poll(async () => {
      await page.mouse.move(x, y);
      return one.evaluate((at) => at.matches(":hover"));
    })
    .toBe(true);
  await page.mouse.click(x, y, { button });
}

test("opens a site that an HTML file on another computer's page links to, once for a click", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  // As the Notebook draws such a file: nothing runs in it, and a link to a site opens a tab.
  const file = await framedIn(
    other,
    "allow-popups allow-popups-to-escape-sandbox",
    `<!doctype html><base href="about:srcdoc" target="_self">
    <a href="https://example.com/site" target="_blank" rel="noopener noreferrer">A site</a>`,
  );
  for (const [presses, button] of (["left", "middle"] as const).entries()) {
    await pressIn(other, file.getByText("A site"), button);
    await expect.poll(running.opened).toHaveLength(presses + 1);
    await other.waitForTimeout(500);
    expect(await running.opened()).toHaveLength(presses + 1);
  }
  expect(new Set(await running.opened())).toEqual(new Set(["https://example.com/site"]));
});

test("opens the browser for a frame of another computer's page once for a press, and never without", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  const frame = await framedIn(
    other,
    "allow-scripts allow-popups allow-popups-to-escape-sandbox",
    `<!doctype html><button>Twice</button>
    <script>
      document.querySelector("button").addEventListener("click", () => {
        window.open("https://example.com/first");
        window.open("https://example.com/second");
      });
      window.open("https://example.com/unasked");
      document.body.dataset.asked = "";
    </script>`,
  );
  await expect(frame.locator("body[data-asked]")).toBeAttached();
  await other.waitForTimeout(500);
  expect(await running.opened()).toEqual([]);
  await pressIn(other, frame.getByText("Twice"));
  await expect.poll(running.opened).toHaveLength(1);
  await other.waitForTimeout(500);
  expect(await running.opened()).toHaveLength(1);
});

test("says that a computer is lost, and is back with it", async ({ desktop }) => {
  const { there, running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  const reached = { daemonId: ID, name: "dev box", port: portOf(there), pass: PASS };
  desktop.other("my-dev-box", { ...reached, isGone: true });
  await expect
    .poll(() => secondTitle(running.app))
    .toBe("dev box (ssh my-dev-box): can't be reached. Ctrl+Alt+2");
  // What was last seen stays: the page itself says that it is out of date.
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  desktop.other("my-dev-box", reached);
  await expect
    .poll(() => secondTitle(running.app), { timeout: 15_000 })
    .toBe("dev box (ssh my-dev-box). Ctrl+Alt+2");
  expect(await other.evaluate(async () => (await fetch("/v1/state")).status)).toBe(200);
});

test("opens another computer's Bazhen one version newer, and says that the app is older than one two newer", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop, { name: "dev box", v: VERSION + 1 });
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  expect(JSON.parse(desktop.toldOthers().split("\n")[0] ?? "")).toMatchObject({ v: VERSION });

  const newest = { daemonId: ID, name: "dev box", port: portOf(there), pass: PASS, v: VERSION + 2 };
  desktop.other("my-dev-box", { ...newest, isGone: true });
  await expect.poll(() => secondTitle(running.app)).toContain("can't be reached");
  desktop.other("my-dev-box", newest);
  const notice = await noticeOf(running.app, "dev box can't be opened.");
  const words = "This app is older than Bazhen on dev box. Update the app.";
  expect(await texts(notice, "p")).toEqual([words]);

  // Nor is one added.
  desktop.other("my-mac", { ...newest, daemonId: MAC_ID, name: "Mac" });
  expect(await add(running, "my-mac")).toEqual(
    refusal("This app is older than Bazhen on my-mac. Update the app."),
  );
});

test("tells that this app was removed there, and adds the computer again", async ({ desktop }) => {
  const { there, running } = await beside(desktop);
  await add(running);
  const { port } = new URL((await otherPage(running)).url());
  await quit(running.app);
  const reached = { daemonId: ID, name: "dev box", port: portOf(there), pass: PASS };
  const refused = { code: "revoked", message: "This app was removed in Settings there." };
  desktop.other("my-dev-box", { ...reached, refused });
  const next = await desktop.launch();
  await press(await strip(next.app), "dev box");
  const notice = await noticeOf(next.app, "This app was removed on dev box.");
  // Its notifications stop with the line, so the strip says so too.
  expect(await secondTitle(next.app)).toBe(
    "dev box (ssh my-dev-box): can't be reached. Ctrl+Alt+2",
  );
  desktop.other("my-dev-box", reached);
  await press(notice, "Add it again");
  const other = await otherPage(next);
  await expect.poll(() => isSeen(next, other)).toBe(true);
  expect(new URL(other.url()).port).toBe(port);
  const ids = desktop
    .toldOthers()
    .trim()
    .split("\n")
    .map((line) => JSON.parse(line).id);
  // As another app, as the one it was is refused for good.
  expect(ids.at(-1)).not.toBe(ids[0]);
});

test("opens another computer where it was, and never where another program listens", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop);
  await add(running);
  const first = new URL((await otherPage(running)).url()).port;
  await (await otherPage(running)).evaluate(() => localStorage.setItem("kept", "yes"));
  await quit(running.app);

  const second = await desktop.launch();
  const again = await otherPage(second);
  expect(new URL(again.url()).port).toBe(first);
  expect(await again.evaluate(() => localStorage.getItem("kept"))).toBe("yes");
  await quit(second.app);

  let came = 0;
  const thief = createServer((socket) => {
    came += 1;
    socket.destroy();
  });
  await new Promise<void>((resolve) => thief.listen(Number(first), "127.0.0.1", resolve));
  const third = await desktop.launch();
  const elsewhere = await otherPage(third);
  await expect.poll(() => texts(elsewhere, "h1")).toEqual(["Stand-in"]);
  expect(new URL(elsewhere.url()).port).not.toBe(first);
  expect([came, there.shown.every((pass) => pass === `Bearer ${PASS}`)]).toEqual([0, true]);
  await new Promise((resolve) => thief.close(resolve));
});

test("removes a computer by a right click, with all it kept", async ({ desktop }) => {
  const { there, running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  const other = await otherPage(running);
  await other.evaluate(() => localStorage.setItem("kept", "yes"));
  const kept = readFileSync(keptIn(desktop), "utf8");
  await saysYes(app);
  await press(await strip(app), "dev box", "right");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  await expect
    .poll(() => there.asked.filter((at) => at.startsWith("/v1/")))
    .toEqual(["/v1/devices", "/v1/devices/dev_app/revoke"]);
  expect(JSON.parse(readFileSync(keptIn(desktop), "utf8"))).toEqual([]);
  await expect.poll(() => other.isClosed()).toBe(true);
  await quit(app);
  // The same computer at the same address, where what its page kept would be found.
  writeFileSync(keptIn(desktop), kept);
  const next = await desktop.launch();
  const again = await otherPage(next);
  await expect.poll(() => texts(again, "h1")).toEqual(["Stand-in"]);
  expect(again.url()).toBe(other.url());
  expect(await again.evaluate(() => localStorage.getItem("kept"))).toBeNull();
});

test("ends the messages with a computer in Bazhen here as it is removed, from the strip or the page", async ({
  desktop,
}) => {
  desktop.gives("pass-of-this-computer");
  const { here, running } = await beside(desktop);
  await expect.poll(() => here.shown).toContain("Bearer pass-of-this-computer");
  const { app, page } = running;
  const ended = () => here.asked.filter((at) => at.startsWith("/v1/computers/"));
  await add(running);
  await addMac(desktop, running);
  expect(ended()).toEqual([]);
  await saysYes(app);
  await press(await strip(app), "dev box", "right");
  await expect.poll(ended).toEqual([`/v1/computers/${ID}/disconnect`]);
  await page.evaluate((id) => globalThis.bazhenDesktop?.remove(id), MAC_ID);
  await expect.poll(ended).toHaveLength(2);
  expect(ended()[1]).toBe(`/v1/computers/${MAC_ID}/disconnect`);
});

test("removes a computer without asking anything of another address", async ({ desktop }) => {
  const { here, there, running } = await beside(desktop);
  await add(running);
  await otherPage(running);
  there.sendsOn(`${here.origin}/planted`);
  await saysYes(running.app);
  await press(await strip(running.app), "dev box", "right");
  await expect.poll(() => there.asked).toContain("/v1/devices/dev_app/revoke");
  await running.page.waitForTimeout(500);
  expect(here.asked).not.toContain("/planted");
});

test("leaves the keyboard with the page shown, whatever a hidden one does", async ({
  desktop,
  session,
}) => {
  test.skip(session === "wayland", "the suite's desktop there has no keyboard");
  const { running } = await beside(desktop);
  await add(running);
  await otherPage(running);
  await quit(running.app);

  const { app, page, ...rest } = await desktop.launch();
  const next = { app, page, ...rest };
  const other = await otherPage(next);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  await strip(app);
  await expect.poll(() => keyboardIn(app)).toBe("this computer's");
  await page.waitForTimeout(500);
  expect(await keyboardIn(app)).toBe("this computer's");
  for (const goes of [
    () => void setTimeout(() => location.reload()),
    () => void setTimeout(() => location.assign("/elsewhere")),
    () => {
      window.focus();
      document.querySelector("textarea")?.focus();
    },
  ]) {
    await other.evaluate(goes);
    await page.waitForTimeout(500);
    expect(await keyboardIn(app)).toBe("this computer's");
  }
  await press(await strip(app), "dev box");
  await expect.poll(() => keyboardIn(app)).toBe("another's");
  await page.evaluate(() => void setTimeout(() => location.reload()));
  await page.waitForTimeout(500);
  expect(await keyboardIn(app)).toBe("another's");
});

test("leaves the keyboard to another program, and has it once the person is back", async ({
  desktop,
  session,
}) => {
  test.skip(session === "wayland", "the suite's desktop there has no keyboard");
  const slow = { name: "dev box", takes: 1_500 };
  const { here, running } = await beside(desktop, slow);
  desktop.other("away-box", { daemonId: ID, port: 1, pass: PASS, isGone: true, ...slow });
  const { app, page } = running;
  const isInFront = () =>
    app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.isFocused());
  const takes = await desktop.neighbour();
  const leaves = async () => {
    takes();
    await expect.poll(isInFront).toBe(false);
  };
  const comesBack = async () => {
    await app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.focus());
    await expect.poll(isInFront).toBe(true);
  };

  await comesBack();
  await expect.poll(() => keyboardIn(app)).toBe("this computer's");
  await leaves();
  const before = here.asked.length;
  await page.evaluate(() => void setTimeout(() => location.reload()));
  await expect.poll(() => here.asked.length).toBeGreaterThan(before);
  await page.waitForTimeout(500);
  expect(await isInFront(), "after this computer's page loaded").toBe(false);
  await comesBack();
  await expect.poll(() => keyboardIn(app)).toBe("this computer's");

  // ssh takes its time, and the person goes on to something else.
  const asked = add(running, "away-box");
  await leaves();
  expect(await asked).toMatchObject({ kind: "refused" });
  await page.waitForTimeout(500);
  expect(await isInFront(), "after ssh failed").toBe(false);
  await comesBack();
  const added = add(running);
  await leaves();
  expect(await added).toEqual(DONE);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  await page.waitForTimeout(500);
  expect(await isInFront(), "after a computer was added").toBe(false);
  await comesBack();
  await expect.poll(() => keyboardIn(app)).toBe("another's");
  await leaves();
  await other.evaluate(() => void setTimeout(() => location.reload()));
  await page.waitForTimeout(500);
  expect(await isInFront(), "after another computer's page loaded").toBe(false);
});

test("follows a page's colour and title no more often than one can see", async ({ desktop }) => {
  const { running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  await running.app.evaluate(({ BaseWindow }) => {
    const [window] = BaseWindow.getAllWindows();
    if (window === undefined) throw new Error("the app has no window");
    globalThis.drawn = { colours: [], titles: [] };
    window.setBackgroundColor = (colour) => void globalThis.drawn.colours.push(colour);
    window.setTitle = (title) => void globalThis.drawn.titles.push(title);
  });
  await other.evaluate(async () => {
    const colour = Object.assign(document.createElement("meta"), { name: "theme-color" });
    document.head.append(colour);
    for (let at = 1; at <= 300; at += 1) {
      colour.content = `#${at.toString(16).padStart(6, "0")}`;
      document.title = `Title ${at}`;
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
  });
  const drawn = () => running.app.evaluate(() => globalThis.drawn);
  await expect.poll(async () => (await drawn()).titles.at(-1)).toBe("Title 300");
  await expect.poll(async () => (await drawn()).colours.at(-1)).toMatch(/^#00012c$/i);
  const { colours, titles } = await drawn();
  expect(Math.max(colours.length, titles.length)).toBeLessThan(60);
});

test("quits though the folder of its sockets can't be taken away", async ({ desktop }) => {
  const { running } = await beside(desktop);
  await add(running);
  await otherPage(running);
  const run = join(desktop.home, "run");
  const folder = join(run, readdirSync(run).find((name) => name.startsWith("bazhen-app-")) ?? "");
  // As where an ssh makes its socket in it at that moment.
  chmodSync(folder, 0o500);
  // Shown, Electron's box for an error in main would keep the app until someone presses OK.
  await running.app.evaluate(({ app, dialog }) => void (dialog.showErrorBox = () => app.exit(1)));
  const code = await quit(running.app);
  chmodSync(folder, 0o700);
  expect(code).toBe(0);
  expect(readdirSync(folder)).not.toEqual([]);
});

test("quits while its pages still change their titles", async ({ desktop }) => {
  const { running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  for (const page of [running.page, other]) {
    await page.evaluate(() => {
      let at = 0;
      setInterval(() => (document.title = String((at += 1))), 5);
    });
  }
  const process = running.app.process();
  const ended = new Promise((resolve) => process.once("exit", resolve));
  await running.app.evaluate(({ app }) => void setTimeout(() => app.quit()));
  expect(
    await Promise.race([ended, new Promise((resolve) => setTimeout(resolve, 10_000, "stays"))]),
  ).toBe(0);
});

test("quits while its pages are still on their way in", async ({ desktop }) => {
  const { running } = await beside(desktop);
  await add(running);
  await otherPage(running);
  const process = running.app.process();
  const ended = new Promise((resolve) => process.once("exit", resolve));
  await running.app.evaluate(({ app, BaseWindow, dialog, webContents }) => {
    // Shown, Electron's box for an error in main would keep the app until someone presses OK.
    dialog.showErrorBox = () => app.exit(1);
    const pages = webContents.getAllWebContents();
    // A page that loads as the window goes comes in after it, or not, as it happens: here each does.
    BaseWindow.getAllWindows()[0]?.once("closed", () => {
      for (const page of pages) {
        const url = page.getURL();
        page.emit("did-navigate", {}, url);
        if (url.startsWith("http")) {
          page.emit("did-navigate-in-page", {}, `${new URL(url).origin}/tasks`, true);
          page.emit("did-navigate-in-page", {}, `${new URL(url).origin}/needs-you`, true);
        }
      }
    });
    setTimeout(() => app.quit());
  });
  expect(
    await Promise.race([ended, new Promise((resolve) => setTimeout(resolve, 10_000, "stays"))]),
  ).toBe(0);
});

test("closes a page that does nothing but change its title", async ({ desktop }) => {
  const { there, running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  there.adds(`<script>
    let at = 0;
    const again = new MessageChannel();
    again.port1.onmessage = () => {
      for (let i = 0; i < 20; i += 1) document.title = String(at += 1);
      // Far longer than the app may take, and not for ever, as it would eat all memory there is.
      if (performance.now() < 6_000) again.port2.postMessage(0);
    };
    again.port2.postMessage(0);
  </script>`);
  const before = there.asked.length;
  await other.evaluate(() => void setTimeout(() => location.reload()));
  await noticeOf(running.app, "Bazhen's page keeps stopping.");
  // Once by itself, and once more by the app.
  expect(there.asked.slice(before)).toEqual(["/", "/"]);
  await press(await strip(running.app), "PC");
  await expect.poll(() => isSeen(running, running.page)).toBe(true);
});

test("has a page again that closed itself, and can still remove its computer", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  const first = await otherPage(running);
  await expect.poll(() => texts(first, "h1")).toEqual(["Stand-in"]);
  await press(await strip(app), "PC");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  await first.evaluate(() => void setTimeout(() => window.close(), 50));
  await expect.poll(() => first.isClosed()).toBe(true);
  const second = await otherPage(running);
  expect(await isSeen(running, page)).toBe(true);
  await press(await strip(app), "dev box");
  await expect.poll(() => isSeen(running, second)).toBe(true);
  // One that does so again at once isn't opened for ever.
  await second.evaluate(() => void setTimeout(() => window.close(), 50));
  const notice = await noticeOf(app, "Bazhen's page keeps stopping.");
  await expect.poll(() => isSeen(running, notice)).toBe(true);
  await saysYes(app);
  await press(await strip(app), "dev box", "right");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  expect(JSON.parse(readFileSync(keptIn(desktop), "utf8"))).toEqual([]);
});

test("lets another computer's page print nothing and show no video of its own window", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  await other.evaluate(() => {
    const button = Object.assign(document.createElement("button"), { textContent: "Leave" });
    const leave = async () => {
      const said: string[] = [];
      addEventListener("beforeprint", () => said.push("printed"));
      window.print();
      const canvas = document.createElement("canvas");
      canvas.getContext("2d")?.fillRect(0, 0, 9, 9);
      const video = Object.assign(document.createElement("video"), { muted: true });
      video.srcObject = canvas.captureStream();
      await video.play();
      await video.requestPictureInPicture().then(
        () => said.push("a video"),
        () => said.push("no video"),
      );
      await navigator.serviceWorker.register("/worker.js").then(
        () => said.push("a worker"),
        // The stand-in has no script there, which would be another reason.
        ({ message }: Error) =>
          said.push(message.includes("Content Security Policy") ? "no worker" : message),
      );
      button.textContent = said.join();
    };
    button.addEventListener("click", () => void leave());
    document.body.append(button);
  });
  await press(other, "Leave");
  await expect.poll(() => texts(other, "button")).toEqual(["no video,no worker"]);
});

/** The page of a frame closed as the one that draws charts is, which starts a worker from a blob. */
const CLOSED =
  `<!doctype html><meta http-equiv="Content-Security-Policy" content="default-src 'none'; ` +
  `script-src 'unsafe-inline'; worker-src blob:"><script>` +
  `const made = new Worker(URL.createObjectURL(new Blob(["postMessage('started')"])));` +
  `made.onmessage = ({ data }) => parent.postMessage(data, "*");` +
  `made.onerror = () => parent.postMessage("refused", "*");</script>`;

test("lets another computer's page start a worker of its own making, and none from an address", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  const closed = await other.evaluate(
    (html) =>
      new Promise((done) => {
        addEventListener("message", ({ data }) => done(data), { once: true });
        const frame = document.createElement("iframe");
        frame.setAttribute("sandbox", "allow-scripts");
        frame.srcdoc = html;
        document.body.append(frame);
      }),
    CLOSED,
  );
  expect(closed).toBe("started");
  // By the rule that stops each, as the stand-in has no script at either address.
  const refused = await other.evaluate(async () => {
    const stopped: string[] = [];
    const both = new Promise<void>((done) => {
      document.addEventListener("securitypolicyviolation", (event) => {
        stopped.push(`${event.effectiveDirective} ${new URL(event.blockedURI).pathname}`);
        if (stopped.length === 2) done();
      });
    });
    const starts = [() => new Worker("/worker.js"), () => new SharedWorker("/shared.js")];
    for (const start of starts) start();
    await both;
    const { message } = await navigator.serviceWorker.register("/service.js").then(
      () => ({ message: "a service worker" }),
      (error: Error) => error,
    );
    return [...stopped.toSorted(), message.includes("Content Security Policy")];
  });
  expect(refused).toEqual(["worker-src /shared.js", "worker-src /worker.js", true]);
});

test(
  "ends the workers of another computer's page with the page, one it shares too",
  ONCE,
  async ({ desktop }) => {
    const { running } = await beside(desktop);
    await add(running);
    const other = await otherPage(running);
    const ticks = () =>
      other.evaluate(
        () =>
          new Promise<number>((done) => {
            let count = 0;
            const channel = new BroadcastChannel("ticks");
            channel.addEventListener("message", () => (count += 1));
            setTimeout(() => {
              channel.close();
              done(count);
            }, 2_000);
          }),
      );
    await other.evaluate(() => {
      const code = `const to = new BroadcastChannel("ticks"); setInterval(() => to.postMessage(1), 50);`;
      const address = URL.createObjectURL(new Blob([code], { type: "text/javascript" }));
      // It asks to go on without its page, which Chromium allows and the app doesn't.
      const options: object = { extendedLifetime: true };
      return new SharedWorker(address, options).port.start();
    });
    expect(await ticks()).toBeGreaterThan(0);
    await other.reload();
    await expect.poll(ticks, { timeout: 15_000 }).toBe(0);
  },
);

test("tells two computers of one name apart in the strip", async ({ desktop }) => {
  const { running } = await beside(desktop, { name: "PC" });
  await add(running);
  await otherPage(running);
  const tiles = await strip(running.app);
  await expect.poll(() => texts(tiles, "nav a")).toEqual(["PCPChere", "PCPCmy-dev-box", "+"]);
});

/** Goes on in `page` as a click on one of its notifications does. */
const clicked = (page: Page) =>
  page.evaluate(() => {
    history.pushState(null, "", "/tasks");
    history.pushState(null, "", "/needs-you");
  });

test("counts on each computer what needs the person there, and on its icon all of it", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  const tiles = await strip(app);
  const last = async () => (await running.counts()).at(-1);
  await page.evaluate(() => (document.title = "(2) Bazhen"));
  await other.evaluate(() => (document.title = "(120) Bazhen"));
  await expect.poll(() => texts(tiles, "nav i")).toEqual(["2", "99+"]);
  await expect.poll(last).toBe(122);
  expect(await secondTitle(app)).toBe("dev box (ssh my-dev-box), 120 need you. Ctrl+Alt+2");
  // What it last said would mislead once it can't be reached.
  desktop.other("my-dev-box", { daemonId: ID, port: portOf(there), pass: PASS, isGone: true });
  await expect.poll(() => texts(tiles, "nav i")).toEqual(["2"]);
  await expect.poll(last).toBe(2);
});

/** What `page` heard of the person since the last look, once `HEARS` is in it. */
const heard = (page: Page) =>
  page.evaluate<boolean[]>(() => Reflect.get(window, "heard").splice(0));
const HEARS = `<script>
  window.heard = [];
  addEventListener("bazhen-attended", ({ detail }) => window.heard.push(detail));
</script>`;

test("tells the page that isn't shown, and no other, whether the person has the app before them", async ({
  desktop,
}) => {
  const { here, there, running } = await beside(desktop);
  here.adds(HEARS);
  there.adds(HEARS);
  const { app, page } = running;
  await page.reload();
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  await expect.poll(async () => (await heard(page)).at(-1)).toBe(true);
  expect(await heard(other)).toEqual([]);
  const turns = (how: "hide" | "show") =>
    app.evaluate(({ BaseWindow }, act) => BaseWindow.getAllWindows()[0]?.[act](), how);
  await turns("hide");
  await expect.poll(() => heard(page)).toEqual([false]);
  await turns("show");
  await expect.poll(async () => (await heard(page)).at(-1)).toBe(true);
  expect(await heard(other)).toEqual([]);
  // The one the person turns away from hears it too, also once it is loaded again.
  await press(await strip(app), "PC");
  await expect.poll(async () => (await heard(other)).at(-1)).toBe(true);
  const loaded = other.waitForEvent("load");
  await other.evaluate(() => location.reload());
  await loaded;
  await expect.poll(async () => (await heard(other)).at(-1)).toBe(true);
});

/** Has the app's clock go on by `ms`, as if it had waited. */
const waits = (app: ElectronApplication, ms: number) =>
  app.evaluate((_electron, more) => {
    const now = performance.now.bind(performance);
    performance.now = () => now() + more;
  }, ms);

/** Has the person go to another program and back. */
const comesBack = (app: ElectronApplication) =>
  app.evaluate(({ BaseWindow }) => {
    const [window] = BaseWindow.getAllWindows();
    window?.blur();
    window?.focus();
  });

test("shows another computer when its notification is clicked, and keeps the keyboard from it", async ({
  desktop,
  session,
}) => {
  const { running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  const tiles = await strip(app);
  await press(tiles, "PC");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  await clicked(other);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  if (session === "x11") {
    // It may have come by itself, so what is typed goes nowhere until the person presses in it.
    await expect.poll(() => keyboardIn(app)).toBe("the app's own");
    await comesBack(app);
    await expect.poll(() => keyboardIn(app)).toBe("the app's own");
    await press(other, "Add a computer");
    await comesBack(app);
    await expect.poll(() => keyboardIn(app)).toBe("another's");
  }
  // This computer's own is trusted, and comes up each time.
  await press(tiles, "dev box");
  await expect.poll(() => isSeen(running, other)).toBe(true);
  await clicked(page);
  await expect.poll(() => isSeen(running, page)).toBe(true);
});

test("types nothing into a page that came up by itself, also where it asks for the keyboard and loads again", async ({
  desktop,
  session,
}) => {
  test.skip(session === "wayland", "a window there never has the keyboard");
  const { there, running } = await beside(desktop);
  const { app, page } = running;
  there.adds(`<input id="field" autofocus><script>
    const asks = () => { window.focus(); document.getElementById("field").focus(); };
    asks();
    setInterval(asks, 10);
  </script>`);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  const types = () =>
    app.evaluate(({ webContents }) => {
      const at = webContents.getFocusedWebContents();
      at?.sendInputEvent({ type: "keyDown", keyCode: "a" });
      at?.sendInputEvent({ type: "char", keyCode: "a" });
      at?.sendInputEvent({ type: "keyUp", keyCode: "a" });
    });
  const typed = () =>
    other.evaluate(() => {
      const field = document.getElementById("field");
      return field instanceof HTMLInputElement ? field.value : null;
    });
  await press(await strip(app), "PC");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  await clicked(other);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  const staysOut = async () => {
    for (let tries = 0; tries < 5; tries += 1) {
      await other.waitForTimeout(100);
      expect(await keyboardIn(app)).toBe("the app's own");
      await types();
    }
    await other.waitForTimeout(100);
    expect(await typed()).toBe("");
  };
  await staysOut();
  const loaded = other.waitForEvent("load");
  await other.evaluate(() => location.reload());
  await loaded;
  await staysOut();
  // The same page has it once the person presses in it.
  await press(other, "Add a computer");
  await comesBack(app);
  await expect.poll(() => keyboardIn(app)).toBe("another's");
  // The window may still be coming back as the first is typed.
  await expect
    .poll(async () => {
      await types();
      return typed();
    })
    .toContain("a");
});

for (const [where, isX11] of [
  ["another page", false],
  ["another program", true],
] as const)
  test(`keeps a page away for a minute that the person left at once for ${where}`, async ({
    desktop,
    session,
  }) => {
    test.skip(isX11 && session === "wayland", "a window there never loses the keyboard");
    const { running } = await beside(desktop);
    const { app, page } = running;
    await add(running);
    const other = await otherPage(running);
    await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
    const tiles = await strip(app);
    const leaves = async () => {
      await press(tiles, "PC");
      await expect.poll(() => isSeen(running, page)).toBe(true);
    };
    await leaves();
    await clicked(other);
    await expect.poll(() => isSeen(running, other)).toBe(true);
    if (isX11) {
      const takes = await desktop.neighbour();
      takes();
      await expect
        .poll(() => app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.isFocused()))
        .toBe(false);
      await waits(app, 11_000);
      await leaves();
    } else {
      await leaves();
      await waits(app, 11_000);
    }
    await clicked(other);
    await page.waitForTimeout(300);
    expect(await isSeen(running, page)).toBe(true);
    await waits(app, 60_000);
    await clicked(other);
    await expect.poll(() => isSeen(running, other)).toBe(true);
  });

test("stays with the page shown while another's loads and goes to its first screen", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop);
  const { app, page } = running;
  there.adds(`<script>
    if (location.pathname === "/") history.replaceState(null, "", "/needs-you");
  </script>`);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => other.url()).toContain("/needs-you");
  await press(await strip(app), "PC");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  const before = there.asked.length;
  await other.evaluate(() => void setTimeout(() => (location.href = "/")));
  await expect.poll(() => there.asked.length).toBeGreaterThan(before);
  await expect.poll(() => other.url()).toContain("/needs-you");
  await page.waitForTimeout(300);
  expect(await isSeen(running, page)).toBe(true);
});

test("goes to a computer by the key of its place, and leaves the key alone without one", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  const { app, page } = running;
  /** From main, as Playwright's own keys don't pass by it. */
  const pressed = (at: Page, keyCode: string) =>
    app.evaluate(
      ({ webContents }, [url, key = ""]) => {
        const view = webContents.getAllWebContents().find((one) => one.getURL() === url);
        view?.sendInputEvent({ type: "keyDown", keyCode: key, modifiers: ["control", "alt"] });
      },
      [at.url(), keyCode],
    );
  const got = () => page.evaluate<string[]>(() => Reflect.get(window, "keys"));
  await untilDrawn(page);
  await pressed(page, "1");
  await expect.poll(got).toEqual(["Control+Alt+1"]);
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  await pressed(other, "1");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  await pressed(page, "3");
  await expect.poll(got).toEqual(["Control+Alt+1", "Control+Alt+3"]);
  await pressed(page, "2");
  await expect.poll(() => isSeen(running, other)).toBe(true);
  expect(await got()).toEqual(["Control+Alt+1", "Control+Alt+3"]);
});

test("has the computers in the order the person drags them to, and at the next start", async ({
  desktop,
  session,
}) => {
  const { running } = await beside(desktop);
  const { app } = running;
  await add(running);
  await addMac(desktop, running);
  const tiles = await strip(app);
  const names = () => texts(tiles, "nav a span");
  const middles = await tiles.evaluate(() =>
    [...document.querySelectorAll("nav a")].map((one) => {
      const box = one.getBoundingClientRect();
      return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    }),
  );
  const [first, second, third] = middles;
  if (first === undefined || second === undefined || third === undefined) throw new Error("few");
  const shown = () =>
    tiles.evaluate(() => document.querySelector("[aria-current] span")?.textContent);
  await expect.poll(shown).toBe("Mac");
  const dragged = async (from: typeof first, to: typeof first) => {
    await tiles.mouse.move(from.x, from.y);
    await tiles.mouse.down();
    // As a hand does, after a while and by way of what is between.
    await tiles.waitForTimeout(200);
    await tiles.mouse.move(to.x, (from.y + to.y) / 2);
    await tiles.mouse.move(to.x, to.y);
    await tiles.mouse.up();
  };
  // As a hand's press does, which Playwright's doesn't.
  await app.evaluate(({ webContents }, url) => {
    webContents
      .getAllWebContents()
      .find((one) => one.getURL() === url)
      ?.focus();
  }, tiles.url());
  // Over the one you sit at, which stays the first.
  await dragged(third, first);
  await expect.poll(names).toEqual(["PC", "Mac", "dev box"]);
  if (session === "x11") await expect.poll(() => keyboardIn(app)).toBe("another's");
  await dragged(first, third);
  await tiles.waitForTimeout(200);
  expect([await names(), await shown()]).toEqual([["PC", "Mac", "dev box"], "Mac"]);
  const kept = () => JSON.parse(readFileSync(keptIn(desktop), "utf8"));
  expect(kept()).toMatchObject([{ name: "Mac" }, { name: "dev box" }]);
  await saysYes(app, "Move up");
  await press(tiles, "dev box", "right");
  await expect.poll(names).toEqual(["PC", "dev box", "Mac"]);
  expect(kept()).toMatchObject([{ name: "dev box" }, { name: "Mac" }]);
});

test("removes a computer that can't be reached once this computer's page asks", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => told(running)).toEqual(["dev box"]);
  desktop.other("my-dev-box", { daemonId: ID, port: portOf(there), pass: PASS, isGone: true });
  await expect.poll(() => told(running)).toEqual(["dev box, away"]);
  await press(await strip(app), "PC");
  await page.evaluate((id) => globalThis.bazhenDesktop?.remove(id), ID);
  await expect.poll(() => told(running)).toEqual([]);
  expect(JSON.parse(readFileSync(keptIn(desktop), "utf8"))).toEqual([]);
  await expect.poll(() => other.isClosed()).toBe(true);
  expect(await isSeen(running, page)).toBe(true);
});

test("asks once about a removal, however often it is asked for in the strip", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  const { app } = running;
  await add(running);
  await otherPage(running);
  await saysYes(app);
  await app.evaluate(({ dialog }) => {
    globalThis.went = [];
    dialog.showMessageBox = (_window: unknown, options?: { message: string }) => {
      globalThis.went.push(options?.message ?? "");
      return new Promise(() => undefined);
    };
  });
  const tiles = await strip(app);
  await press(tiles, "dev box", "right");
  await press(tiles, "dev box", "right");
  await tiles.waitForTimeout(300);
  expect(await app.evaluate(() => globalThis.went)).toEqual(["Remove dev box (ssh my-dev-box)?"]);
});

test("moves a computer as this computer's page asks, and to no place that isn't there", async ({
  desktop,
}) => {
  const { running } = await beside(desktop);
  const { app, page } = running;
  await add(running);
  await addMac(desktop, running);
  const move = (id: string, to: number) =>
    page.evaluate(([one, at]) => globalThis.bazhenDesktop?.move(one, at), [id, to] as const);
  await move(MAC_ID, 0);
  await expect.poll(() => told(running)).toEqual(["Mac", "dev box"]);
  expect(await texts(await strip(app), "nav a span")).toEqual(["PC", "Mac", "dev box"]);
  const kept = () => JSON.parse(readFileSync(keptIn(desktop), "utf8"));
  expect(kept()).toMatchObject([{ name: "Mac" }, { name: "dev box" }]);
  for (const to of [-1, 2]) await move(MAC_ID, to);
  await move("host_nobody", 0);
  expect(kept()).toMatchObject([{ name: "Mac" }, { name: "dev box" }]);
});

/** What the window's own title is. */
const windowTitle = (app: ElectronApplication) =>
  app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.getTitle());

test("renames a computer that can't be reached, for this app alone, and keeps that name", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop);
  await add(running);
  await otherPage(running);
  await quit(running.app);
  const reached = { daemonId: ID, port: portOf(there), pass: PASS, name: "dev box" };
  desktop.other("my-dev-box", { ...reached, isGone: true });

  const second = await desktop.launch();
  const { app } = second;
  const notice = await noticeOf(app, "dev box can't be reached.");
  await expect.poll(() => told(second)).toEqual(["dev box, away"]);
  expect(await edit(second, "basement")).toEqual(DONE);
  await expect.poll(() => told(second)).toEqual(["basement, away"]);
  const kept = () => JSON.parse(readFileSync(keptIn(desktop), "utf8"));
  expect(kept()).toMatchObject([{ name: "basement", isRenamed: true }]);
  await expect
    .poll(() => texts(notice, "h1").catch(() => []))
    .toEqual(["basement can't be reached."]);

  // Its own name comes with each connection, and in its page's title.
  desktop.other("my-dev-box", reached);
  await press(await strip(app), "basement");
  const other = await otherPage(second);
  await expect.poll(() => texts(other, "h1")).toEqual(["Stand-in"]);
  await other.evaluate(() => {
    document.title = "(2) dev box · Bazhen";
  });
  await expect.poll(() => windowTitle(app)).toBe("(2) basement · Bazhen");
  expect(await texts(await strip(app), "nav a span")).toEqual(["PC", "basement"]);
  await quit(app);

  const third = await desktop.launch();
  await expect.poll(async () => texts(await otherPage(third), "h1")).toEqual(["Stand-in"]);
  expect(await texts(await strip(third.app), "nav a span")).toEqual(["PC", "basement"]);
});

test("has a computer go by its own name again once the person empties theirs", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop);
  const { app } = running;
  await add(running);
  await otherPage(running);
  await press(await strip(app), "PC");
  const names = async () => texts(await strip(app), "nav a span");
  expect(await edit(running, "basement")).toEqual(DONE);
  expect(await edit(running, "")).toEqual(DONE);
  // Its own is told by the next connection.
  expect(await names()).toEqual(["PC", "basement"]);
  const reached = { daemonId: ID, port: portOf(there), pass: PASS, name: "dev box" };
  desktop.other("my-dev-box", { ...reached, isGone: true });
  await expect.poll(() => secondTitle(app)).toContain("can't be reached");
  desktop.other("my-dev-box", reached);
  // One nobody looks at is called again only after a while, and at once as it is shown.
  await press(await strip(app), "basement");
  await expect.poll(names).toEqual(["PC", "dev box"]);
});

test("reaches a computer another way once the same Bazhen answers, with all its page kept", async ({
  desktop,
}) => {
  const { there, running } = await beside(desktop);
  await add(running);
  const other = await otherPage(running);
  await other.evaluate(() => localStorage.setItem("kept", "yes"));
  const kept = () => JSON.parse(readFileSync(keptIn(desktop), "utf8"));
  const before = kept();
  const reached = { daemonId: ID, port: portOf(there), pass: PASS, name: "dev box" };
  desktop.other("me@dev", { ...reached, takes: 300 });
  expect(await edit(running, "dev box", "me@dev")).toEqual(DONE);
  expect(kept()).toEqual([{ ...before[0], destination: "me@dev" }]);
  await expect.poll(() => other.isClosed()).toBe(true);
  const again = await otherPage(running);
  await expect.poll(() => texts(again, "h1")).toEqual(["Stand-in"]);
  expect(again.url()).toBe(other.url());
  expect(await again.evaluate(() => localStorage.getItem("kept"))).toBe("yes");
  // Nothing was asked of it over the line it left.
  expect(there.asked.filter((at) => at.startsWith("/v1/"))).toEqual([]);
});

test("changes nothing of a computer where another answers, or none", async ({ desktop }) => {
  const { running } = await beside(desktop);
  await add(running);
  await addMac(desktop, running);
  const stranger = { daemonId: `host_${"3".repeat(32)}`, port: 7900, pass: PASS };
  desktop.other("a-stranger", stranger);
  const before = readFileSync(keptIn(desktop), "utf8");
  for (const [to, why] of [
    ["my-mac", "Mac answers there, not dev box."],
    ["a-stranger", "Another Bazhen answers there, not dev box."],
    [
      "nowhere",
      "ssh: Could not resolve hostname nowhere: Name or service not known. " +
        "Try again once that computer is on, or remove it and add it again.",
    ],
    ["-oProxyCommand=true", "ssh takes no such name. Try it in a terminal first."],
  ] as const) {
    expect(await edit(running, "basement", to)).toEqual({
      kind: "refused",
      why: `Nothing was changed, and the old address is kept. ${why}`,
    });
  }
  expect(readFileSync(keptIn(desktop), "utf8")).toBe(before);
  expect(await told(running)).toEqual(["dev box", "Mac"]);
});

test("adds and edits a computer in Bazhen's own Settings, from the strip on", async ({
  desktop,
}) => {
  const here = await standIn({ isBuilt: true });
  servers.push(here);
  const there = await serve();
  there.admit(PASS);
  desktop.other("my-dev-box", {
    daemonId: ID,
    port: portOf(there),
    pass: PASS,
    name: "dev box",
  });
  const running = await desktop.launch(here.origin);
  const { app, page } = running;
  await page.goto(`${here.origin}/settings`);
  await page.getByRole("button", { name: "Add a computer" }).click();
  await page.getByLabel("What you type after ssh").fill("my-dev-box");
  await page.getByRole("button", { name: "Add computer" }).click();
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);

  await saysYes(app, "Edit");
  await press(await strip(app), "dev box", "right");
  await expect.poll(() => isSeen(running, page)).toBe(true);
  const dialog = page.getByRole("dialog", { name: "Edit dev box" });
  await dialog.getByLabel("Name").fill("basement");
  await dialog.getByLabel("What you type after ssh").fill("nowhere");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog.getByRole("alert")).toContainText("Could not resolve hostname nowhere");
  await dialog.getByLabel("What you type after ssh").fill("my-dev-box");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.getByRole("button", { name: "Edit basement" })).toBeVisible();
  await expect.poll(async () => texts(await strip(app), "nav a span")).toEqual(["PC", "basement"]);

  await press(await strip(app), "Add a computer");
  await expect(page.getByRole("dialog", { name: "Add a computer" })).toBeVisible();
});

/** A page that does what the Mac's menu asks of it, and keeps what that was. */
const TAKES = `<script>
  window.picked = [];
  addEventListener("bazhen-menu", (event) => {
    event.preventDefault();
    window.picked.push(event.detail);
  });
</script>`;
/** What the pages took so far. */
const taken = (...pages: Page[]) =>
  Promise.all(pages.map((page) => readIn(page, () => globalThis.picked)));
/** How often `server` was asked for its page. */
const loads = ({ asked }: StandIn) => asked.filter((url) => url === "/").length;

test("has the page shown do what the menu asks, and brings the window up for it", async ({
  desktop,
}) => {
  const { here, there, running } = await beside(desktop);
  const { app, page } = running;
  here.adds(TAKES);
  there.adds(TAKES);
  await page.reload();
  expect(await app.evaluate(({ Menu }) => Menu.getApplicationMenu())).toBeNull();
  await add(running);
  const other = await otherPage(running);
  await expect.poll(() => isSeen(running, other)).toBe(true);
  const isUp = () =>
    app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.isVisible() ?? false);
  const hide = () => app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.hide());

  for (const what of ["settings", "page.reload", "config.reload"]) {
    await hide();
    await expect.poll(isUp).toBe(false);
    await pick(app, what);
    await expect.poll(isUp).toBe(true);
  }
  await expect
    .poll(() => taken(page, other))
    .toEqual([[], ["settings", "page.reload", "config.reload"]]);

  // The computers are this one's alone to manage.
  await hide();
  await pick(app, "computers");
  await expect.poll(isUp).toBe(true);
  await expect.poll(() => isSeen(running, page)).toBe(true);
  await expect.poll(() => openings(running)).toEqual([{ what: "computers" }]);
  await pick(app, "settings");
  await expect.poll(() => taken(page)).toEqual([["settings"]]);
});

test("loads an older page anew itself, and says what that page can't do", async ({ desktop }) => {
  const { here, there, running } = await beside(desktop);
  const { app } = running;
  const said = await boxes(app);
  const before = loads(here);
  await pick(app, "page.reload");
  await expect.poll(() => loads(here)).toBe(before + 1);
  await add(running);
  await expect.poll(async () => isSeen(running, await otherPage(running))).toBe(true);
  const beforeThere = loads(there);
  await pick(app, "page.reload");
  await expect.poll(() => loads(there)).toBe(beforeThere + 1);
  await otherPage(running);
  await pick(app, "settings");
  await expect.poll(said).toHaveLength(1);
  await pick(app, "config.reload");
  await expect
    .poll(said)
    .toEqual([
      "The Bazhen on dev box is older than this app. Open Settings in its page.",
      "The Bazhen on dev box is older than this app. Press Reload in its Settings.",
    ]);
});

test(
  "says that a page in an endless loop doesn't answer, and has it back once opened again",
  ONCE,
  async ({ desktop }) => {
    const { here, there, running } = await beside(desktop);
    const { app } = running;
    await add(running);
    const said = await boxes(app);
    const stuck = async (page: Page, name: string, server: StandIn) => {
      await expect.poll(() => isSeen(running, page)).toBe(true);
      await page.evaluate(() => {
        setTimeout(() => {
          for (;;);
        });
      });
      const before = loads(server);
      const saidBefore = (await said()).length;
      await pick(app, "config.reload");
      await expect
        .poll(async () => (await said()).slice(saidBefore), { timeout: 10_000 })
        .toEqual([
          `The page of ${name} doesn't answer. config.toml wasn't reloaded. If it stays so, quit Bazhen and open it again. Agents and terminals run on.`,
        ]);
      // The app asks for the page anew, which a page that is only slow comes back by. The loop stays.
      await pick(app, "page.reload");
      await expect.poll(() => loads(server), { timeout: 10_000 }).toBe(before + 1);
    };
    await stuck(await otherPage(running), "dev box", there);
    await press(await strip(app), "PC");
    await stuck(running.page, "PC", here);

    const closed = app.waitForEvent("close");
    await app.evaluate(({ BaseWindow }) => {
      setTimeout(() => BaseWindow.getAllWindows()[0]?.close());
    });
    await closed;
    // Not by its address: the first view of an app that knows two computers may be the strip.
    const second = await desktop.launch();
    await press(await strip(second.app), "PC");
    const back = await homePage(second);
    await expect.poll(() => isSeen(second, back)).toBe(true);
    expect(await texts(back, "h1")).toEqual(["Stand-in"]);
  },
);

test(
  "tries again what a notice says, and reloads no config.toml behind it",
  ONCE,
  async ({ desktop }) => {
    const here = await serve();
    const { app, page } = await desktop.launch();
    await noticeOf(app, "Bazhen isn't running on this computer.");
    const said = await boxes(app);
    await pick(app, "settings");
    await pick(app, "config.reload");
    await expect
      .poll(said)
      .toEqual(["Bazhen isn't running on this computer. config.toml wasn't reloaded."]);

    // Without the look it takes every two seconds, only the menu has it look.
    await app.evaluate(() => {
      const { setTimeout: later } = globalThis;
      Object.assign(globalThis, {
        setTimeout: (run: () => void, ms?: number) => (ms === 2_000 ? null : later(run, ms)),
      });
    });
    await page.waitForTimeout(2_500);
    await desktop.daemon(here.origin);
    await page.waitForTimeout(2_500);
    expect(loads(here)).toBe(0);
    await pick(app, "page.reload");
    await expect.poll(() => loads(here)).toBe(1);
  },
);

test("opens Bazhen's own Settings at config.toml from the menu, and loads its page anew", async ({
  desktop,
}) => {
  const here = await standIn({ isBuilt: true });
  servers.push(here);
  const { app, page } = await desktop.launch(here.origin);
  const said = await boxes(app);
  await page.goto(`${here.origin}/tasks`);
  await page.getByRole("button", { name: "Go to" }).first().waitFor();
  await page.evaluate(() => {
    globalThis.picked = ["before"];
  });
  await pick(app, "page.reload");
  await expect.poll(() => taken(page)).toEqual([undefined]);
  await page.getByRole("button", { name: "Go to" }).first().waitFor();
  await pick(app, "config.reload");
  await expect(page).toHaveURL(`${here.origin}/settings`);
  await expect(page.getByRole("heading", { name: "config.toml" })).toBeInViewport();
  expect(await said()).toEqual([]);
});
