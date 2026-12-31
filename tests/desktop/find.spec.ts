import type { Page } from "@playwright/test";
import {
  type Desktop,
  type Launcher,
  ONCE,
  type StandIn,
  barInSight,
  hasBar,
  expect,
  standIn,
  test,
} from "./desktop.ts";

const servers: StandIn[] = [];
test.afterEach(async () => {
  for (const server of servers.splice(0)) await server.close();
});

declare global {
  /** In the stand-in's page: what the app asked of it for its search, in order. */
  var asked: string[];
  /** In the stand-in's page: tells the app `what` as soon as it waits for that. */
  var tells: (what: object) => Promise<void>;
}

/**
 * What Bazhen's page does for the search, as `apps/web/src/shell/find-in-page.ts` has it: the word is
 * twice in a list, which is out of reach during a search, and twice in a closed frame.
 */
const FINDS = `<nav>needle and needle</nav>
<iframe title="A document" sandbox="" srcdoc="<p>one needle</p><p>two nee<b>dle</b>s</p>"></iframe>
<script>
  window.asked = [];
  let tell = null;
  addEventListener("bazhen-find", ({ detail }) => {
    if (detail.is === "wait") {
      tell = detail.tell;
      return;
    }
    const list = document.querySelector("nav");
    window.asked.push(detail.is === "done" ? "done " + detail.hadKeyboard : detail.is);
    list.inert = detail.is === "look";
  });
  window.tells = async (what) => {
    while (tell === null) await new Promise((next) => setTimeout(next, 10));
    const to = tell;
    tell = null;
    to(what);
  };
</script>`;

const PLACE = { is: "open", x: 200, y: 20, width: 364 };

/**
 * The app with a page that can be searched, and the keyboard in that page's terminal. On X11 alone, as
 * the suite's desktop on Wayland has no keyboard to give.
 */
async function opened(desktop: Launcher) {
  const server = await standIn();
  servers.push(server);
  server.adds(FINDS);
  const running = await desktop.launch(server.origin);
  await running.page.getByRole("textbox", { name: "Terminal" }).click();
  await expect.poll(() => hasKeyboard(running)).toBe(true);
  return running;
}

/** Whether the window's page has the keyboard. */
const hasKeyboard = ({ app }: Desktop) =>
  app.evaluate(({ webContents }) => webContents.fromId(1)?.isFocused() ?? false);

/** Has the page ask for the bar, and gives the bar's own page. */
async function barOf({ app, page }: Desktop): Promise<Page> {
  const made = app.waitForEvent("window");
  await page.evaluate((what) => globalThis.tells(what), PLACE);
  return made;
}

/** Presses `keyCode` in the bar, as main sees it. */
const press = ({ app }: Desktop, keyCode: string, ...modifiers: "shift"[]) =>
  app.evaluate(
    ({ webContents }, sent) => {
      const bar = webContents.getAllWebContents().find((one) => one.id !== 1);
      for (const type of ["keyDown", "keyUp"] as const) bar?.sendInputEvent({ type, ...sent });
    },
    { keyCode, modifiers },
  );

test(
  "finds words in a closed frame and not in the list beside it, both ways, and gives the keyboard back",
  ONCE,
  async ({ desktop }) => {
    const running = await opened(desktop);
    const bar = await barOf(running);
    const words = bar.getByRole("textbox", { name: "Find in this page" });
    const count = bar.getByRole("status");
    await expect(words).toBeFocused();
    await words.fill("needle");
    await expect(count).toHaveText("1 of 2");
    await press(running, "Return");
    await expect(count).toHaveText("2 of 2");
    await press(running, "Return", "shift");
    await expect(count).toHaveText("1 of 2");
    await words.fill("haystack");
    await expect(count).toHaveText("None");
    expect(await running.page.locator("nav").evaluate((list: HTMLElement) => list.inert)).toBe(
      false,
    );

    await press(running, "Escape");
    await expect.poll(() => hasBar(running)).toBe(false);
    await expect.poll(() => hasKeyboard(running)).toBe(true);
    expect(await running.page.evaluate(() => globalThis.asked.at(-1))).toBe("done true");
  },
);

test("draws the bar over the page, and nothing of it once it closes", ONCE, async ({ desktop }) => {
  const running = await opened(desktop);
  expect(await barInSight(running)).toBe(0);
  await barOf(running);
  await expect.poll(() => barInSight(running)).toBeGreaterThan(0.9);
  await press(running, "Escape");
  await expect.poll(() => barInSight(running)).toBe(0);
});

test(
  "opens no bar for a page that says no place, or that hasn't the keyboard",
  ONCE,
  async ({ desktop }) => {
    const running = await opened(desktop);
    const { app, page } = running;
    const refused = () =>
      page.evaluate(() => globalThis.asked.filter((one) => one === "done true").length);
    await page.evaluate((what) => globalThis.tells(what), { ...PLACE, x: "left" });
    await expect.poll(refused).toBe(1);

    await app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.blur());
    await expect.poll(() => hasKeyboard(running)).toBe(false);
    await page.evaluate((what) => globalThis.tells(what), PLACE);
    await expect.poll(refused).toBe(2);
    expect(await hasBar(running)).toBe(false);
  },
);

test(
  "takes the bar away as its page goes, and opens it over the next with the words still in it",
  ONCE,
  async ({ desktop }) => {
    const running = await opened(desktop);
    const bar = await barOf(running);
    const words = bar.getByRole("textbox", { name: "Find in this page" });
    await words.fill("needle");
    await running.page.reload();
    await expect.poll(() => hasBar(running)).toBe(false);
    await expect.poll(() => hasKeyboard(running)).toBe(true);

    await running.page.evaluate((what) => globalThis.tells(what), PLACE);
    await expect.poll(() => hasBar(running)).toBe(true);
    await expect(words).toHaveValue("needle");
    await press(running, "Return");
    await expect(bar.getByRole("status")).toHaveText("1 of 2");
  },
);

test(
  "opens and takes the keyboard only where the person is in its page",
  ONCE,
  async ({ desktop }) => {
    const running = await opened(desktop);
    const { app, page } = running;
    await barOf(running);
    await app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.blur());
    const inFront = () =>
      app.evaluate(({ BaseWindow }) => BaseWindow.getAllWindows()[0]?.isFocused() ?? false);
    await expect.poll(inFront).toBe(false);
    await page.evaluate((what) => globalThis.tells(what), PLACE);
    await expect.poll(() => hasBar(running)).toBe(false);
    expect(await inFront()).toBe(false);
  },
);

test("keeps a held Escape from the page until it is let go", ONCE, async ({ desktop }) => {
  const running = await opened(desktop);
  const { app, page } = running;
  await barOf(running);
  await app.evaluate(({ webContents }) => {
    const [bar, shown] = [
      webContents.getAllWebContents().find((one) => one.id !== 1),
      webContents.fromId(1),
    ];
    const escape = { type: "keyDown", keyCode: "Escape" } as const;
    bar?.sendInputEvent(escape);
    shown?.sendInputEvent({ ...escape, modifiers: ["isautorepeat"] });
    shown?.sendInputEvent({ ...escape, type: "keyUp" });
    shown?.sendInputEvent({ type: "keyDown", keyCode: "F9" });
    shown?.sendInputEvent(escape);
  });
  await expect.poll(() => page.evaluate(() => globalThis.keys)).toEqual(["F9", "Escape"]);
  await expect.poll(() => hasBar(running)).toBe(false);
});

test(
  "leaves the focus to a page the person went back to, as what was searched there goes",
  ONCE,
  async ({ desktop }) => {
    const running = await opened(desktop);
    const { app, page } = running;
    await barOf(running);
    await expect.poll(() => hasKeyboard(running)).toBe(false);
    await app.evaluate(({ webContents }) => webContents.fromId(1)?.focus());
    await expect.poll(() => hasKeyboard(running)).toBe(true);
    await page.evaluate(() => globalThis.tells({ is: "gone" }));
    await expect.poll(() => hasBar(running)).toBe(false);
    await expect.poll(() => page.evaluate(() => globalThis.asked.at(-1))).toBe("done false");
  },
);
