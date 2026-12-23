import type { Page } from "@playwright/test";
import {
  BUNDLED_FACES,
  bundledFaces,
  expect,
  appPage,
  screen,
  terminalFontFamily,
  terminalGrid,
  test,
} from "./page.ts";
import { closeOpenedShells, PROMPT, shell } from "./shell-page.ts";

test.afterEach(({ page }) => closeOpenedShells(page));

const FACES = [
  "JetBrainsMono NFM 400 normal",
  "JetBrainsMono NFM 700 normal",
  "JetBrainsMono NFM 400 italic",
  "JetBrainsMono NFM 700 italic",
  "JetBrainsMono NFM Symbols 400 700 normal",
  "JetBrainsMono NFM Symbols 400 700 italic",
];
const withStatus = (status: string) => FACES.map((face) => `${face}: ${status}`);
/** The terminal's font files, and not the app's text face's. */
const TERMINAL_FONT_FILES = "**/JetBrainsMonoNFM-*.woff2";
/** The regular face's file, which the page fetches as it starts. */
const REGULAR_FONT_FILE = "**/JetBrainsMonoNFM-Regular.woff2";

/** How wide `text` draws in the terminal's family, as the page's own canvas measures it. */
const widthIn = (page: Page, family: string, text: string) =>
  page.evaluate<number>(`(() => {
    const context = document.createElement("canvas").getContext("2d");
    context.font = ${JSON.stringify(`15px ${family}`)};
    return context.measureText(${JSON.stringify(text)}).width;
  })()`);

test("draws a terminal in the bundled font, loaded before it opens, an icon as wide as a letter", async ({
  page,
}) => {
  await shell(page);
  const family = String(await terminalFontFamily(page));
  expect(family).toMatch(/^"JetBrainsMono NFM", "JetBrainsMono NFM Symbols", /);
  expect(await bundledFaces(page)).toEqual(withStatus("loaded"));
  // U+E0B0, Powerline's divider, and U+F0001, a Material Design icon from plane 15.
  const letter = await widthIn(page, family, "W");
  expect([
    await widthIn(page, family, "\u{e0b0}"),
    await widthIn(page, family, "\u{f0001}"),
  ]).toEqual([letter, letter]);
});

test("draws a terminal in the device's own font first, then the bundled one", async ({ page }) => {
  await page.addInitScript({
    content: `localStorage.setItem("bazhen.fontFamily", "Iosevka Term, serif");`,
  });
  await shell(page);
  expect(await terminalFontFamily(page)).toMatch(
    /^"Iosevka Term", serif, "JetBrainsMono NFM", "JetBrainsMono NFM Symbols", /,
  );
});

test("fetches the regular face as the app starts, and none of the symbols until an icon draws", async ({
  page,
}) => {
  // Held until the faces are read, so it is still loading then, not loaded.
  const regular = Promise.withResolvers<void>();
  await page.route(REGULAR_FONT_FILE, async (route) => {
    await regular.promise;
    await route.continue();
  });
  // Read as the app's script has run, before any text is laid out to fetch a face by using it.
  await page.addInitScript(
    `addEventListener("DOMContentLoaded", () => { window.facesAtStart = ${BUNDLED_FACES}; })`,
  );
  await page.goto(appPage("/"), { waitUntil: "domcontentloaded" });
  await expect
    .poll(() => page.evaluate("window.facesAtStart"))
    .toEqual([
      "JetBrainsMono NFM 400 normal: loading",
      "JetBrainsMono NFM 700 normal: unloaded",
      "JetBrainsMono NFM 400 italic: unloaded",
      "JetBrainsMono NFM 700 italic: unloaded",
      "JetBrainsMono NFM Symbols 400 700 normal: unloaded",
      "JetBrainsMono NFM Symbols 400 700 italic: unloaded",
    ]);
  regular.resolve();
  await expect.poll(() => bundledFaces(page)).toContain("JetBrainsMono NFM 400 normal: loaded");
  expect(
    (await bundledFaces(page)).filter((face) => face.startsWith("JetBrainsMono NFM Symbols")),
  ).toEqual([
    "JetBrainsMono NFM Symbols 400 700 normal: unloaded",
    "JetBrainsMono NFM Symbols 400 700 italic: unloaded",
  ]);
});

test("opens a terminal on the fallback fonts when the bundled font can't load", async ({
  page,
}) => {
  await page.route(TERMINAL_FONT_FILES, (route) => route.abort());
  await shell(page);
  expect(await screen(page)).toMatch(PROMPT);
  expect(await bundledFaces(page)).toEqual(withStatus("error"));
});

test("opens a terminal once it has waited 5 s for a font that never arrives", async ({ page }) => {
  await page.route(TERMINAL_FONT_FILES, () => undefined);
  const start = Date.now();
  await shell(page, "domcontentloaded");
  expect(Date.now() - start).toBeGreaterThanOrEqual(5_000);
  expect(await bundledFaces(page)).toEqual(withStatus("loading"));
});

test("measures a terminal again when its font arrives after it has opened", async ({ page }) => {
  await shell(page);
  const measured = await terminalGrid(page);
  // Past the 5 s the terminal waits, with time to see it open on the fallback first.
  await page.route(TERMINAL_FONT_FILES, async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 8_000));
    await route.continue();
  });
  // The page fetches the regular face as it starts, so it is held until the terminal has opened.
  const regular = Promise.withResolvers<void>();
  await page.route(REGULAR_FONT_FILE, async (route) => {
    await regular.promise;
    await route.continue();
  });
  await shell(page, "domcontentloaded");
  expect(await bundledFaces(page)).toEqual(withStatus("loading"));
  expect(await terminalGrid(page)).not.toBe(measured);
  regular.resolve();
  await expect.poll(() => bundledFaces(page), { timeout: 15_000 }).toEqual(withStatus("loaded"));
  await expect.poll(() => terminalGrid(page)).toBe(measured);
});

/** The app's text faces, `<weight>: <status>`, as the page's `document.fonts` holds them. */
const textFaces = (page: Page) =>
  page.evaluate<string[]>(`[...document.fonts]
    .filter((face) => face.family.replaceAll('"', "") === "Geist")
    .map((face) => face.weight + ": " + face.status)
    .toSorted()`);

// Running text, mostly lower case: what the fallback face is fitted to the width of.
const SAMPLE = "Waiting on review of the shell's working directory, three agents idle";

test("draws the app's text in the bundled Geist, one variable face for every weight of the type scale", async ({
  page,
}) => {
  await page.goto(appPage("/"));
  expect(await page.evaluate("getComputedStyle(document.body).fontFamily")).toMatch(
    /^Geist, "Geist Fallback", system-ui, sans-serif$/,
  );
  await expect.poll(() => textFaces(page)).toContain("100 900: loaded");
  expect((await textFaces(page)).map((face) => face.split(":")[0])).toEqual(["100 900"]);
});

test("falls back, until Geist arrives, to a face drawn as wide as Geist", async ({ page }) => {
  await page.goto(appPage("/"));
  await expect.poll(() => textFaces(page)).toContain("100 900: loaded");
  await page.evaluate(`document.fonts.load('15px "Geist Fallback"')`);
  const geist = await widthIn(page, "Geist", SAMPLE);
  const fallback = await widthIn(page, '"Geist Fallback"', SAMPLE);
  const system = await widthIn(page, "sans-serif", SAMPLE);
  // The fallback is Arial scaled to Geist's width; unscaled, Arial is about 5% narrower.
  expect(Math.abs(fallback / geist - 1)).toBeLessThan(0.02);
  expect(Math.abs(system / geist - 1)).toBeGreaterThan(0.02);
});
