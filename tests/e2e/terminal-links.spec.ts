import type { Locator, Page } from "@playwright/test";
import { appPage, expect, screen, terminalGrid, test, viewportTop } from "./page.ts";
import { closeOpenedShells, input, probe, run, shell, toCell } from "./shell-page.ts";

// Addresses in a shell's output, opened from its page: the page, the daemon and a holder. The page
// is on a dev server's origin, as through a tunnel, so the daemon's own address is another one.

const SITE = "https://site.example/";
const notice = (page: Page) => page.locator(".terminal-link");
const topOf = async (at: Locator) => (await at.boundingBox())?.y ?? Number.NaN;

test.beforeEach(async ({ page }) => {
  // xterm.js's own way to open a link asks first.
  page.on("dialog", (dialog) => {
    throw new Error(`the page asked: ${dialog.message()}`);
  });
  await page
    .context()
    .route(`${SITE}**`, (route) =>
      route.fulfill({ contentType: "text/html", body: "<h1>The site</h1>" }),
    );
});
test.afterEach(({ page }) => closeOpenedShells(page));

/** The address the daemon says it serves the app at, on its own computer. */
async function served(page: Page): Promise<string> {
  const health: unknown = await (await page.request.get(appPage("/v1/health"))).json();
  return String(Reflect.get(Object(health), "page"));
}

/** Where `text` last starts on the terminal, by its column and its line. */
async function cellOf(page: Page, id: string, text: string): Promise<[number, number]> {
  const lines = (await screen(page, id)).split("\n");
  const row = lines.findLastIndex((line) => line.includes(text));
  return [(lines[row] ?? "").lastIndexOf(text), row];
}

/** `text` marked as a link to `address`, as `printf` takes it. */
const mark = (address: string, text: string) =>
  `\\033]8;;${address}\\033\\\\${text}\\033]8;;\\033\\\\`;

/** Prints `text` in the shell, as `printf` takes it, and waits until it ends on the screen in `end`. */
async function print(page: Page, id: string, text: string, end: string) {
  await run(page, `clear; printf '${text}\\n'`);
  const last = async () =>
    (await screen(page, id)).split("\n").filter((line) => line.trim() !== "");
  await expect.poll(async () => (await last()).at(-2)?.trimEnd()).toMatch(new RegExp(`${end}$`));
}

/** Clicks the cell `right` of where `text` last starts. */
async function click(page: Page, id: string, text: string, right = 2, down = 0) {
  const [col, row] = await cellOf(page, id, text);
  await toCell(page, id, down === 0 ? col + right : right, row + down);
  await page.mouse.down();
  await page.mouse.up();
}

/** Clicks as `click` does, and answers what the tab it opened is at and knows of the app. */
async function opened(page: Page, act: () => Promise<void>) {
  const opening = page.context().waitForEvent("page");
  await act();
  const tab = await opening;
  await expect(tab.getByRole("heading", { name: "The site" })).toBeVisible();
  const knows = await tab.evaluate<unknown>("[window.opener === null, document.referrer]");
  const at = tab.url();
  await tab.close();
  expect(knows).toEqual([true, ""]);
  return at;
}

/** Taps the cell `right` of where `text` last starts. */
async function tap(page: Page, id: string, text: string, right = 2) {
  const [col, row] = await cellOf(page, id, text);
  const box = await page.locator(".terminal-well .xterm-screen").boundingBox();
  const [cols = 1, rows = 1] = String(await terminalGrid(page, id))
    .split("x")
    .map(Number);
  const y = row - (await viewportTop(page, id));
  await page.touchscreen.tap(
    (box?.x ?? 0) + ((col + right + 0.5) * (box?.width ?? 0)) / cols,
    (box?.y ?? 0) + ((y + 0.5) * (box?.height ?? 0)) / rows,
  );
}

test("an address in a shell opens by a click: a page of Bazhen's in place, with the way back to the shell, and a site in a tab of its own", async ({
  page,
}) => {
  const id = await shell(page);
  const at = appPage(`/shells/${id}`);
  const long = `${SITE}${"0123456789".repeat(25)}`;
  await print(page, id, `at ${await served(page)}/notebook. (${long})`, "\\)");
  await click(page, id, "/notebook");
  await expect(page).toHaveURL(appPage("/notebook"));
  await page.goBack();
  await expect(page).toHaveURL(at);
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toContain("/notebook");

  expect(await opened(page, () => click(page, id, "(https", 4))).toBe(long);
  // Its second row, which the shell's terminal wrapped it to.
  expect(await opened(page, () => click(page, id, "(https", 4, 1))).toBe(long);
  await expect(page).toHaveURL(at);

  // What the holder draws again.
  await page.reload();
  await expect.poll(() => screen(page, id), { timeout: 15_000 }).toContain("(https");
  expect(await opened(page, () => click(page, id, "(https", 4, 1))).toBe(long);
});

test("a link a shell's program marked says its address under the mouse, and opens it with no question", async ({
  page,
}) => {
  const id = await shell(page);
  await print(
    page,
    id,
    `${mark(`${SITE}real`, "the page")} ${mark("file:///etc/passwd", "a file")} end`,
    "end",
  );
  const [col, row] = await cellOf(page, id, "the page");
  await toCell(page, id, col + 2, row);
  await expect(notice(page)).toHaveText(`${SITE}real`);
  expect(await opened(page, () => click(page, id, "the page"))).toBe(`${SITE}real`);
  await click(page, id, "a file");
  await expect(notice(page)).toHaveCount(0);
  expect(page.context().pages()).toHaveLength(1);
});

test("an address in a program with the mouse opens by Ctrl+click, which the program isn't sent, and a plain click is the program's", async ({
  page,
}) => {
  const program = await probe(page, "--mouse", `--print=see ${SITE}held for more`);
  const { id } = program;
  const [col, row] = await cellOf(page, id, "https");
  await toCell(page, id, col + 2, row);
  await expect(notice(page)).toHaveText(`Ctrl+click opens ${SITE}held`);
  const since = program.mark();
  await click(page, id, "https");
  const top = await viewportTop(page, id);
  const cell = `${col + 3};${row - top + 1}`;
  const clicked = Buffer.from(`\x1b[<0;${cell}M\x1b[<0;${cell}m`).toString("hex");
  await expect.poll(() => program.received(since)).toBe(clicked);
  expect(page.context().pages()).toHaveLength(1);

  await page.keyboard.down("Control");
  expect(await opened(page, () => click(page, id, "https"))).toBe(`${SITE}held`);
  await page.keyboard.up("Control");
  await input(page).press("y");
  await expect.poll(() => program.received(since)).toMatch(/79$/);
  expect(program.received(since)).not.toContain(Buffer.from("\x1b[<16").toString("hex"));
});

test.describe("on a phone", () => {
  test.use({ hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } });

  test("a tap opens an address, in a program with the mouse too, and first says one its text hides", async ({
    page,
  }) => {
    const link = `\\e]8;;${SITE}real\\e\\the page\\e]8;;\\e\\`;
    const program = await probe(page, "--mouse", `--print=${link} ${SITE}held`);
    const { id } = program;
    const since = program.mark();
    expect(await opened(page, () => tap(page, id, "https"))).toBe(`${SITE}held`);
    // Again at the same place, the finger having been elsewhere on the page.
    await page.locator(".terminal-head").tap();
    expect(await opened(page, () => tap(page, id, "https"))).toBe(`${SITE}held`);
    await tap(page, id, "the page");
    await expect(notice(page).getByText(`${SITE}real`)).toBeVisible();
    expect(page.context().pages()).toHaveLength(1);
    expect(await opened(page, () => notice(page).getByRole("button", { name: "Open" }).tap())).toBe(
      `${SITE}real`,
    );
    await expect(notice(page)).toHaveCount(0);
    expect(program.received(since)).not.toContain(Buffer.from("\x1b[<0").toString("hex"));
  });

  test("an address longer than a low terminal has room for is said from its start", async ({
    page,
  }) => {
    const site = `https://${"account.example.".repeat(14)}site.example/`;
    const link = `\\e]8;;${site}${"x".repeat(400)}\\e\\the page\\e]8;;\\e\\`;
    const { id } = await probe(page, `--print=${link}`);
    await page.setViewportSize({ width: 390, height: 270 });
    await expect.poll(async () => (await terminalGrid(page, id))?.split("x")[1]).toMatch(/^.$/);
    await tap(page, id, "the page");
    const said = notice(page).getByText(site);
    await expect(said).toBeVisible();
    expect(await topOf(said)).toBeGreaterThanOrEqual(await topOf(page.locator(".terminal-well")));
  });
});
