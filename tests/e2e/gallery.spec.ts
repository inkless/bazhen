import { existsSync, readdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { AxeBuilder } from "@axe-core/playwright";
import type { Browser, CDPSession, Locator, Page } from "@playwright/test";
import { expect, test } from "./page-base.ts";
import { refuseOutsideRenderer } from "./renderer.ts";
import { softKeyboard } from "./soft-keyboard.ts";
import { COMPONENTS, storyIdsInSource } from "./stories.ts";

const SCHEMES = ["light", "dark"] as const;
const SIZES = [
  { width: 390, height: 844 },
  { width: 1280, height: 800 },
] as const;
/** The one instant every screenshot is taken at, so a story that shows a time doesn't churn. */
const SHOT_AT = new Date("2026-01-01T12:00:00Z");
const SNAPSHOTS = fileURLToPath(new URL("gallery.spec.ts-snapshots", import.meta.url));
/** WCAG 2.2 AA and axe's best practices; `target-size` (2.5.8) comes with `wcag22aa`. */
const AXE_TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"];

/** Every story, read from the story files as this file loads, so each gets tests of its own. */
const STORIES = storyIdsInSource();
const COMPONENT_STORIES = storyIdsInSource([COMPONENTS]);

type Scheme = (typeof SCHEMES)[number];
type Size = (typeof SIZES)[number];

/**
 * Whether a story has a baseline in one scheme at one size: a shared component's has one, in light
 * at 1280px, where the window squeezes none of them.
 */
const pictured = (id: string, scheme: Scheme, size: Size) =>
  COMPONENT_STORIES.includes(id) && scheme === "light" && size.width === 1280;

const shotName = (id: string, scheme: Scheme, size: Size) =>
  `${id}--${scheme}-${String(size.width)}.png`;

/**
 * Stories shot again under forced colours with no motion, where the tones and the pulse are gone
 * and shape alone tells their states apart.
 */
const FORCED_COLOURS = [
  "lamp--states",
  "switch--on-and-off",
  "checkbox--several",
  "button--shows-and-hides",
];
const forcedShotName = (id: string) => `${id}--forced-colours.png`;

/** The id of every story the gallery's sidebar links to. */
async function storyIds(page: Page): Promise<string[]> {
  await page.goto("/gallery.html");
  const links = page.getByRole("navigation", { name: "Stories" }).getByRole("link");
  // The sidebar draws once the stories are gathered: an empty list is a failure, not no stories.
  await expect(links.first()).toBeVisible();
  const hrefs = await Promise.all((await links.all()).map((link) => link.getAttribute("href")));
  // A story's hash is its id, and a group's is its title alone.
  return hrefs.map((href) => (href ?? "").slice(1)).filter((id) => id.includes("--"));
}

const read = (page: Page, expression: string) => page.evaluate<unknown>(expression);

/** A CSS property's computed value on an element, custom properties included. */
const computed = (element: Locator, property: string) =>
  element.evaluate(
    (el, name) => el.ownerDocument.defaultView?.getComputedStyle(el).getPropertyValue(name),
    property,
  );

/**
 * Opens a story's frame and waits until it has drawn: the story ready, nothing busy (a terminal
 * well opens once its faces have settled), and every face the page asked for loaded, none failed
 * or still loading. A face that doesn't load fails by name; it is never waited out.
 */
async function drawn(page: Page, id: string, scheme: string, input = "fine"): Promise<void> {
  const what = `${id} in ${scheme}`;
  const coarse = input === "coarse" ? "&input=coarse" : "";
  await page.goto(`/gallery.html?frame=${id}&scheme=${scheme}${coarse}`);
  await expect(page.locator("html"), what).toHaveAttribute("data-story", "ready");
  await expect(page.locator('[aria-busy="true"]'), what).toHaveCount(0);
  // A string, as the e2e package has no DOM types.
  const faces = await page.evaluate<{ family: string; face: string; status: string }[]>(
    "document.fonts.ready.then(() => [...document.fonts].map((face) => ({ " +
      "family: face.family.replaceAll('\"', ''), " +
      "face: `${face.family} ${face.weight} ${face.style}`, status: face.status })))",
  );
  expect(
    faces.filter(({ status }) => status === "error" || status === "loading"),
    `${what}: faces not loaded`,
  ).toEqual([]);
  expect(
    faces.filter(({ status }) => status === "loaded").map(({ family }) => family),
    `${what}: the families loaded`,
  ).toContain("Geist");
}

/**
 * Whether a violation fails: every one of a WCAG rule, whatever its impact, and a serious or
 * critical one of a rule tagged best-practice alone, since a story is a fragment of a page and the
 * page-level ones (a landmark, a region) don't fit it.
 */
const fails = (rule: { tags: string[]; impact?: string | null }) =>
  rule.tags.some((tag) => tag.startsWith("wcag")) ||
  rule.impact === "serious" ||
  rule.impact === "critical";

/** What axe finds wrong on the page as it is, each as a soft failure of the test. */
async function passesAxe(page: Page): Promise<void> {
  const results = await new AxeBuilder({ page }).withTags(AXE_TAGS).analyze();
  const violations = results.violations.filter(fails).flatMap((rule) =>
    rule.nodes.map((node) => {
      const why = (node.failureSummary ?? "").replaceAll("\n", " ");
      return `${rule.id} (${rule.impact ?? "no impact"}) at ${node.target.join(" ")}: ${why}`;
    }),
  );
  // What axe couldn't decide, such as contrast over an image, doesn't fail: it is in the
  // report for the review to read.
  await test.info().attach("axe incomplete", {
    body: JSON.stringify(results.incomplete, null, 2),
    contentType: "application/json",
  });
  expect.soft(violations, "axe's violations").toEqual([]);
  const ran = [...results.passes, ...results.inapplicable, ...results.incomplete];
  expect
    .soft(
      [...ran, ...results.violations].some((rule) => rule.id === "target-size"),
      "axe's target-size ran",
    )
    .toBe(true);
}

/** The stories of an HTML file, drawn in a frame whose sandbox runs no script, and words of each. */
const FRAMED: ReadonlyMap<string, string> = new Map([
  ["file-in-the-notebook--html", "No script ran."],
  ["file-in-the-notebook--html-pictures", "As the page is now."],
  ["file-in-the-notebook--html-charts", "That is all."],
  ["file-in-the-notebook--decisions", "A refused card empties the cart today."],
  ["file-in-the-notebook--decisions-for-anyone", "A refused card empties the cart today."],
  ["file-in-the-notebook--decisions-asked-about", "A refused card empties the cart today."],
  ["file-in-the-notebook--nothing-left-to-decide", "A refused card empties the cart today."],
]);
/**
 * What the browser says of a script such a frame doesn't run, nor the empty one the app ends its page
 * with. Playwright and axe add some to every frame, an empty one too, so it doesn't fail those
 * stories, which are held to have no script of their own in either.
 */
const SCRIPT_KEPT_OUT = ["about:srcdoc", "about:blank"].map(
  (address) =>
    `Blocked script execution in '${address}' because the document's frame is sandboxed and the ` +
    "'allow-scripts' permission is not set.",
);

/** What goes wrong on the page as it draws `id`, filled as it comes: any of it fails the story. */
function errorsOf(page: Page, id: string): readonly string[] {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  // A widget reports a misuse it survives, such as an icon button's blank label, on the console, as
  // React's development build does.
  page.on("console", (message) => {
    if (message.type() !== "error") return;
    // The app sends a page that asks for decisions to a place in it.
    const said = message.text().replace(/#bz-[\w-]+(?=' because )/, "");
    if (FRAMED.has(id) && SCRIPT_KEPT_OUT.includes(said)) return;
    errors.push(message.text());
  });
  return errors;
}

/**
 * The one test of `id` in one scheme at one size, which opens it once for every check. Once the
 * story has drawn each check is soft, so one that fails hides none after it. A story `drawn` gives
 * up on, such as one still busy or missing a face, ends the test there, but for the page's errors.
 */
function holds(id: string, scheme: Scheme, size: Size): void {
  const shot = pictured(id, scheme, size);
  const at = `${scheme} at ${String(size.width)}px`;
  const title = `${id} draws with no error${shot ? ", looks as its baseline" : ""} and passes axe in ${at}`;
  test(title, { tag: shot ? ["@renderer"] : [] }, async ({ page }) => {
    if (shot) {
      refuseOutsideRenderer();
      await page.clock.setFixedTime(SHOT_AT);
    }
    const errors = errorsOf(page, id);
    // No fade is sampled half-way: axe reads colours as they end.
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize(size);
    try {
      await drawn(page, id, scheme);
      await expect.soft(page.locator(".gallery-failed"), "the story's failure").toHaveCount(0);
      await expect
        .soft(page.locator("html"), "the page's theme")
        .toHaveAttribute("data-theme", scheme);
      // Before axe, which adds its script to the page and opens a blank one over it.
      if (shot) {
        await expect
          .soft(page, "the story's picture")
          .toHaveScreenshot(shotName(id, scheme, size), { fullPage: true });
      }
      const words = FRAMED.get(id);
      if (words !== undefined) {
        // What draws a page's charts is a frame of the app's own beside it, which nobody sees.
        const framed = page.frameLocator("iframe:not([hidden])");
        await expect(framed.getByText(words)).toBeVisible();
        await expect.soft(framed.locator("script"), "the frame's scripts").toHaveCount(0);
        // One for each of the app's marks, which holds a frame and nothing else, then the empty one.
        const other = `iframe[name]:not([srcdoc="<iframe></iframe>"])`;
        await expect.soft(framed.locator(other), "frames of anyone else").toHaveCount(0);
        const last = "iframe:not([name])";
        await expect.soft(framed.locator(last), "the app's empty frame").toHaveCount(1);
        const empty = framed.frameLocator(last).locator("head > *, body > *");
        await expect.soft(empty, "what the app's empty frame holds").toHaveCount(0);
      }
      await passesAxe(page);
    } finally {
      expect.soft(errors, "the page's errors").toEqual([]);
    }
  });
}

for (const id of STORIES) {
  for (const scheme of SCHEMES) {
    for (const size of SIZES) holds(id, scheme, size);
  }
}

test("what React warns of as a story draws is one of the errors that fail it", async ({ page }) => {
  const errors = errorsOf(page, "warns");
  await drawn(page, "warns", "light");
  expect(errors).toEqual([expect.stringContaining('should have a unique "key" prop')]);
});

for (const id of FORCED_COLOURS) {
  test(`${id} looks as its baseline in forced colours`, { tag: "@renderer" }, async ({ page }) => {
    refuseOutsideRenderer();
    await page.clock.setFixedTime(SHOT_AT);
    await page.emulateMedia({ forcedColors: "active", reducedMotion: "reduce" });
    await page.setViewportSize(SIZES[1]);
    await drawn(page, id, "light");
    await expect(page).toHaveScreenshot(forcedShotName(id), { fullPage: true });
  });
}

test(
  "every lamp state draws a shape of its own in forced colours, with no motion",
  { tag: "@renderer" },
  async ({ page }) => {
    refuseOutsideRenderer();
    await page.emulateMedia({ forcedColors: "active", reducedMotion: "reduce" });
    await drawn(page, "lamp--states", "light");
    const lamps = page.locator(".lamp");
    const states = await lamps.evaluateAll((all) => all.map((el) => el.dataset["state"] ?? ""));
    // LAMP_STATES in packages/web-ui/src/tone.ts, which an e2e spec may not import.
    expect(states).toHaveLength(10);
    // Each state is drawn by the one lamp, in one place, so two alike shapes draw alike pixels.
    const lamp = lamps.first();
    const drawnAs: string[] = [];
    for (const state of states) {
      await lamp.evaluate((el, name) => {
        el.dataset["state"] = name;
      }, state);
      drawnAs.push((await lamp.screenshot()).toString("base64"));
    }
    expect(new Set(drawnAs).size).toBe(states.length);
  },
);

test(
  "a lamp in forced colours takes its parent's forced text colour, as in a button or a link",
  { tag: "@renderer" },
  async ({ page }) => {
    refuseOutsideRenderer();
    await page.emulateMedia({ forcedColors: "active", reducedMotion: "reduce" });
    await drawn(page, "lamp--states", "light");
    const { inParents, canvasText } = await page
      .locator(".lamp")
      .first()
      .evaluate((lamp) => {
        const doc = lamp.ownerDocument;
        const view = doc.defaultView;
        if (view === null) throw new Error("the lamp is in no window");
        const colourOf = (el: typeof lamp, name: string) =>
          view.getComputedStyle(el).getPropertyValue(name);
        const probe = doc.createElement("span");
        probe.style.color = "CanvasText";
        lamp.after(probe);
        const canvas = colourOf(probe, "color");
        probe.remove();
        const parents = ["<button>", '<a href="#">'].map((open) => {
          const holder = doc.createElement("div");
          holder.innerHTML = `${open}${lamp.outerHTML}`;
          lamp.after(holder);
          const parent = holder.firstElementChild;
          const inside = parent?.firstElementChild;
          if (!parent || !inside) throw new Error(`no lamp drawn inside ${open}`);
          const drawnAs = {
            parent: colourOf(parent, "color"),
            lamp: colourOf(inside, "border-top-color"),
          };
          holder.remove();
          return drawnAs;
        });
        return { inParents: parents, canvasText: canvas };
      });
    for (const { parent, lamp } of inParents) expect(lamp).toBe(parent);
    // A link's forced colour is LinkText, not CanvasText, so this case tells the two rules apart.
    expect(inParents[1]?.parent).not.toBe(canvasText);
  },
);

/** What came of each chart of the story that is open: a picture's words, or why there is none. */
const chartsIn = (page: Page) =>
  page
    .getByRole("list", { name: "What came of each" })
    .getByRole("listitem")
    .evaluateAll((all) =>
      all.map((one) => one.querySelector("img")?.getAttribute("alt") ?? one.textContent),
    );
const PIE = "33%, 67%, One, Two";

for (const [does, first] of [
  ["Loops for ever", ["stopped", PIE, PIE]],
  // The first is an answer as any other. The second was asked for as its worker was ended.
  ["Answers without end", ["too-large", PIE, PIE]],
  ["Answers with a script", ["failed", PIE, PIE]],
] as const) {
  test(`a chart's worker that ${does.toLowerCase()} is ended, and the charts after it are drawn`, async ({
    page,
  }) => {
    await drawn(page, "chart-drawer--taken-over", "light");
    await page.getByRole("button", { name: does }).click();
    await expect.poll(() => chartsIn(page), { timeout: 20_000 }).toEqual(first);
  });
}

test("a chart's worker reaches no address, no other script and nothing the browser keeps", async ({
  page,
}) => {
  // Counted where they arrive: the browser's own list also names those the page's rules refused.
  const arrived: string[] = [];
  await page.context().route("**/reached", async (route) => {
    arrived.push(route.request().method());
    await route.fulfill({ headers: { "access-control-allow-origin": "*" }, body: "" });
  });
  await drawn(page, "chart-drawer--taken-over", "light");
  await page.getByRole("button", { name: "Reaches out" }).click();
  await expect.poll(() => chartsIn(page)).toEqual(["nothing", "nothing", "nothing"]);
  expect(arrived).toEqual([]);
  // It would have been seen: the page itself may ask for the same.
  await page.evaluate("fetch('/reached')");
  expect(arrived).toEqual(["GET"]);
});

/** The colour of the first chart's ground as it is on the page, in its corner. */
async function groundOf(page: Page): Promise<string> {
  const shot = await page.locator(".chart img").first().screenshot();
  return page.evaluate<string>(`(async () => {
    const picture = new Image();
    picture.src = "data:image/png;base64,${shot.toString("base64")}";
    await picture.decode();
    const point = new OffscreenCanvas(1, 1).getContext("2d");
    point.drawImage(picture, -4, -4);
    return String(point.getImageData(0, 0, 1, 1).data.slice(0, 3));
  })()`);
}

// Only a build settles the page's colours for one scheme, so no smaller test can tell.
test("a chart on the page follows a switch of its theme, there and back", async ({ page }) => {
  await drawn(page, "file-in-the-notebook--markdown-charts", "light");
  await expect(page.locator(".chart img")).toHaveCount(4);
  const light = await groundOf(page);
  const turn = (to: string) => page.evaluate(`document.documentElement.dataset.theme = "${to}"`);
  await turn("dark");
  await expect.poll(() => groundOf(page)).toBe("17,19,21");
  await turn("light");
  await expect.poll(() => groundOf(page)).toBe(light);
  expect(light).toBe("252,252,250");
});

// Only a browser lays it out. The pie is 617 wide, and can't be arranged anew.
test("a chart too wide is whole down to half its size, and scrolls at 60% in a narrower place", async ({
  page,
}) => {
  await drawn(page, "file-in-the-notebook--markdown-charts", "light");
  const pie = page.locator(".chart-room").filter({ has: page.getByRole("img", { name: /^Pie/ }) });
  const widthIn = async (room: number) => {
    await pie.evaluate(
      (element, width) => element.setAttribute("style", `width: ${width}px`),
      room,
    );
    return (await pie.getByRole("img").boundingBox())?.width;
  };
  expect(await widthIn(700)).toBe(617);
  expect(await widthIn(360)).toBe(360);
  expect(await widthIn(309)).toBe(309);
  expect(await widthIn(308)).toBeCloseTo(370.2, 1);
});

test("a chart pressed is large over the page, after a reload too, until a step back", async ({
  page,
}) => {
  await drawn(page, "file-in-the-notebook--markdown-charts", "light");
  await page
    .getByRole("button", { name: /^Show it large: Flowchart/ })
    .first()
    .click();
  const large = page.getByRole("dialog", { name: "Flowchart" });
  await expect(large.getByRole("img")).toBeVisible();
  await page.reload();
  await expect(large.getByRole("img")).toBeVisible();
  await page.goBack();
  await expect(large).toHaveCount(0);
  await expect(page.locator(".chart img")).toHaveCount(4);
});

test("the gallery lists exactly the stories the story files export", async ({ page }) => {
  expect(STORIES).not.toEqual([]);
  expect((await storyIds(page)).toSorted()).toEqual(STORIES);
  // The page has gathered every story file by now, so what one of them loads for the whole page shows.
  const body = await page.evaluate<unknown>(`(() => {
    const { body } = document;
    return { overflow: getComputedStyle(body).overflow, height: String(body.computedStyleMap().get("height")) };
  })()`);
  expect(body, "a story brought in a page-wide stylesheet, which clips every story").toEqual({
    overflow: "visible",
    height: "auto",
  });
});

test("a screenshot test refuses to run where the renderer's marker is missing", () => {
  const missing = join(SNAPSHOTS, "no-such-marker");
  expect(() => {
    refuseOutsideRenderer(missing);
  }).toThrow(`${missing} is missing`);
  expect(() => {
    refuseOutsideRenderer(fileURLToPath(import.meta.url));
  }).not.toThrow();
});

test("the baselines are exactly the screenshots the stories make", () => {
  const shots = STORIES.flatMap((id) =>
    SCHEMES.flatMap((scheme) =>
      SIZES.filter((size) => pictured(id, scheme, size)).map((size) => shotName(id, scheme, size)),
    ),
  );
  // With no story named, redrawing would delete every baseline.
  expect(shots).not.toEqual([]);
  expect(FORCED_COLOURS.filter((id) => !STORIES.includes(id))).toEqual([]);
  const named = new Set([...shots, ...FORCED_COLOURS.map(forcedShotName)]);
  const held = existsSync(SNAPSHOTS) ? readdirSync(SNAPSHOTS) : [];
  const orphaned = held.filter((name) => !named.has(name)).toSorted();
  // Redrawing them drops the baselines of a story that's gone, so the copy brought back holds
  // only the stories' own.
  const redrawing = test.info().config.updateSnapshots === "all";
  for (const name of redrawing ? orphaned : []) {
    rmSync(join(SNAPSHOTS, name));
  }
  expect({
    missing: redrawing ? [] : [...named].filter((name) => !held.includes(name)).toSorted(),
    orphaned: redrawing ? [] : orphaned,
  }).toEqual({ missing: [], orphaned: [] });
});

test("a story that isn't there is refused in words", async ({ page }) => {
  await page.goto("/gallery.html?frame=no-such--story&scheme=light");
  await expect(page.getByRole("alert")).toHaveText("No story no-such--story.");
  await expect(page.locator("html")).toHaveAttribute("data-story", "failed");
});

test("the index shows the stories of the one group its hash names, and follows it", async ({
  page,
}) => {
  const shown = page.getByRole("main").getByRole("region");
  await page.goto("/gallery.html#button");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Button");
  await expect(shown.first()).toHaveAttribute("id", /^button--/);
  const ids = STORIES.filter((id) => id.startsWith("button--"));
  await expect(page.locator(".gallery-story")).toHaveCount(ids.length);

  await page.getByRole("navigation").getByRole("link", { name: "Lamp", exact: true }).click();
  await expect(page).toHaveURL(/#lamp$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Lamp");

  await page.goto("/gallery.html#no-such");
  await expect(page.locator(".gallery-failed")).toHaveText("Nothing is at #no-such.");
});

const top = (element: Locator) => element.evaluate((el) => el.scrollTop);

test("the index's sidebar and its stories each scroll alone, and a story's link scrolls to it", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 500 });
  // A group taller than the window, whose link is in view with the sidebar at its top.
  await page.goto("/gallery.html#agent-details");
  const index = page.locator(".gallery-index");
  const content = page.getByRole("main");
  await expect(page.locator(".gallery-story").first()).toBeVisible();

  await content.hover();
  await page.mouse.wheel(0, 200);
  await expect.poll(() => top(content)).toBeGreaterThan(0);
  expect(await top(index)).toBe(0);
  const at = await top(content);

  await index.hover();
  await page.mouse.wheel(0, 200);
  await expect.poll(() => top(index)).toBeGreaterThan(0);
  expect(await top(content)).toBe(at);
  expect(await read(page, "document.scrollingElement?.scrollTop")).toBe(0);

  await page.goto("/gallery.html#lamp");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Lamp");
  expect(await top(content)).toBe(0);

  await page.goto("/gallery.html#tokens--type");
  await expect(page.locator("#tokens--type")).toBeInViewport();
  expect(await top(content)).toBeGreaterThan(0);
});

test("the index's theme switch draws its stories in the scheme, and a reload keeps it", async ({
  page,
}) => {
  await page.goto("/gallery.html#colour-tokens");
  const story = page.getByRole("region", { name: "Colour tokens, Semantic" });
  const swatch = story.getByRole("row").filter({ hasText: "--color-bg" }).locator("span");
  const swatches: (string | undefined)[] = [];
  for (const [label, scheme] of [
    ["Light", "light"],
    ["Dark", "dark"],
  ] as const) {
    await page.getByRole("radiogroup", { name: "Theme" }).getByText(label).click();
    await expect(story.getByRole("table", { name: `${scheme} colours` })).toBeVisible();
    await expect(story.getByRole("link", { name: "Open alone" })).toHaveAttribute(
      "href",
      `?frame=colour-tokens--semantic&scheme=${scheme}`,
    );
    swatches.push(await computed(swatch, "background-color"));
  }
  expect(swatches[0]).toMatch(/^(rgb|oklch|color)\(/);
  expect(swatches[0]).not.toBe(swatches[1]);

  await page.reload();
  await expect(page).toHaveURL(/theme=dark#colour-tokens$/);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
});

test("the index's filter narrows its links and leaves the stories shown", async ({ page }) => {
  await page.goto("/gallery.html#button");
  const nav = page.getByRole("navigation", { name: "Stories" });
  await nav.getByRole("searchbox", { name: "Filter stories" }).fill("lamp states");
  await expect(nav.getByRole("link")).toHaveText(["Lamp", "States"]);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Button");
  await nav.getByRole("searchbox").fill("zzz");
  await expect(nav.getByText("No story matches.")).toBeVisible();
});

const GROUPS = [...new Set(STORIES.map((id) => id.split("--")[0] ?? ""))];
for (const group of GROUPS) {
  test(`${group}'s stories together leave the index's sidebar in reach`, async ({ page }) => {
    await page.goto(`/gallery.html#${group}`);
    await expect(page.locator(".gallery-story").first()).toBeVisible();
    await expect(page.locator('[aria-busy="true"]')).toHaveCount(0);
    await expect(page.locator(".gallery-failed")).toHaveCount(0);
    // By preset, which a modal hides it from; and a real click, which an overlay over it takes.
    const nav = page.getByRole("navigation", { name: "Stories" });
    await nav.getByRole("button", { name: "Coarse input" }).click({ timeout: 5000 });
    await expect(page).toHaveURL(/input=coarse/);
  });
}

/**
 * Of each block of a program, or of its sheet, that holds a right-to-left letter, its text, and its letters
 * in the order they are drawn: down the lines, and from left to right.
 */
const DRAWN_ORDER = `[...document.querySelectorAll(
  ".settings-part code, .read-sheet :is(p, dd, pre, .plugin-file-name, .shown-line > span)")].flatMap((block) => {
    if (!/[\\u05d0-\\u05ea]/.test(block.textContent)) return [];
    const drawn = [];
    const texts = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
    while (texts.nextNode()) {
      const { data } = texts.currentNode;
      for (let at = 0; at < data.length; at++) {
        const range = document.createRange();
        range.setStart(texts.currentNode, at);
        range.setEnd(texts.currentNode, at + 1);
        const { top, left } = range.getBoundingClientRect();
        if (data[at].trim() !== "") drawn.push({ letter: data[at], top: Math.round(top), left });
      }
    }
    drawn.sort((a, b) => a.top - b.top || a.left - b.left);
    return [{
      held: block.textContent.replace(/\\s/g, ""),
      drawn: drawn.map(({ letter }) => letter).join(""),
    }];
  })`;

for (const [id, blocks] of [
  ["plugins--right-to-left", 1],
  ["plugin-sheet--right-to-left", 3],
  ["plugin-sheet--right-to-left-changed", 5],
] as const) {
  test(`${id} draws every letter in the order the file holds it`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await drawn(page, id, "light");
    const found = await page.evaluate<{ held: string; drawn: string }[]>(DRAWN_ORDER);
    expect(found.map((block) => block.drawn)).toEqual(found.map((block) => block.held));
    expect(found).toHaveLength(blocks);
    // An element's innerText leaves out the spaces its style folds together.
    const path = page.locator(".settings-part code, .read-sheet dd").first();
    expect(await path.innerText()).toBe(await path.textContent());
  });
}

for (const { device, size } of [
  { device: "an iPad's Safari", size: { width: 1194, height: 730 } },
  { device: "a small iPad", size: { width: 1133, height: 660 } },
]) {
  test(`the start form shows more than one preset, in a list as long as they are, on ${device}`, async ({
    page,
  }) => {
    await page.setViewportSize(size);
    await page.goto("/gallery.html?frame=start-an-agent--own-preset&scheme=light");
    const dialog = page.getByRole("dialog", { name: "Start an agent" });
    const presets = dialog.locator(".start-agent-preset");
    await expect(presets).toHaveCount(6);
    await expect(presets.nth(0)).toBeInViewport({ ratio: 1 });
    await expect(presets.nth(1)).toBeInViewport({ ratio: 1 });
    // The dialog's body is what scrolls, so one scroll reaches the last.
    expect(
      await dialog
        .locator(".start-agent-preset-list")
        .evaluate((list) => list.scrollHeight - list.clientHeight),
    ).toBe(0);
    await expect(dialog.getByRole("button", { name: "Start", exact: true })).toBeInViewport({
      ratio: 1,
    });
  });
}

for (const size of [...SIZES, { width: 820, height: 1180 }]) {
  test(`Change keeps its size beside a folder too long for its line, which is read whole, ${String(size.width)} wide`, async ({
    page,
  }) => {
    await page.setViewportSize(size);
    const change = page.getByRole("button", { name: "Change the directory" });
    const sizeBeside = async (story: string) => {
      await drawn(page, `start-an-agent--${story}`, "light");
      return change.evaluate((button) => {
        const { width, height } = button.getBoundingClientRect();
        return { width, height };
      });
    };
    const short = await sizeBeside("more");
    expect(await sizeBeside("long-folder")).toEqual(short);
    const folder = page.locator(".start-agent-folder");
    // Over more lines than one, and none of it past the words' own box, which ends before the button.
    expect(await folder.evaluate((path) => path.getClientRects().length)).toBeGreaterThan(1);
    const words = page.locator(".start-agent-where > p");
    expect(await words.evaluate((p) => p.scrollWidth - p.clientWidth)).toBe(0);
    const [text, button] = [await words.boundingBox(), await change.boundingBox()];
    expect((text?.x ?? Infinity) + (text?.width ?? 0)).toBeLessThanOrEqual(button?.x ?? 0);
  });
}

test("a list's choices go under each other on a phone whose text is three times as large", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await drawn(page, "notebook--all-projects", "light");
  const choices = page.locator(".list-page-choices .button");
  await expect(choices).toHaveCount(2);
  await page.addStyleTag({ content: "html { font-size: 300%; }" });
  // How far each reaches past the window's right edge, in whole pixels.
  const past = await choices.evaluateAll((all) =>
    all.map((one) => Math.max(0, Math.ceil(one.getBoundingClientRect().right - 390))),
  );
  expect(past).toEqual([0, 0]);
});

test("a story that draws an overlay open waits for its button on the index", async ({ page }) => {
  await page.goto("/gallery.html#dialog--form");
  const form = page.getByRole("region", { name: "Dialog, Form" });
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  for (let time = 0; time < 2; time++) {
    await form.getByRole("button", { name: "Open", exact: true }).click();
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
  }
  // Another theme redraws the story, and leaves what was closed closed.
  await page.getByRole("radiogroup", { name: "Theme" }).getByText("Dark").click();
  await expect(form.getByRole("link", { name: "Open alone" })).toHaveAttribute(
    "href",
    "?frame=dialog--form&scheme=dark",
  );
  await expect(dialog).toHaveCount(0);
});

test("coarse input draws the coarse pointer's tokens under a mouse", async ({ page }) => {
  await page.goto("/gallery.html?frame=button--variants&scheme=light");
  const fine = await computed(page.locator("html"), "--size-hit-min");
  expect(fine).toMatch(/^\d+px$/);
  await page.goto("/gallery.html?frame=button--variants&scheme=light&input=coarse");
  expect(await computed(page.locator("html"), "--size-hit-min")).not.toBe(fine);

  await page.goto("/gallery.html#button");
  const toggle = page.getByRole("button", { name: "Coarse input" });
  await toggle.click();
  await expect(page).toHaveURL(/input=coarse#button$/);
  const story = page.getByRole("region", { name: "Button, Variants" });
  expect(await computed(story, "--size-hit-min")).not.toBe(fine);
  await toggle.click();
  expect(await computed(story, "--size-hit-min")).toBe(fine);
});

test("focus is ringed once Tab has moved it, not after a click or another key", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=button--variants&scheme=light");
  const [first, second] = [page.getByRole("button").nth(0), page.getByRole("button").nth(1)];
  await page.keyboard.press("Escape");
  await first.focus();
  await expect(first).toHaveCSS("outline-style", "none");
  await page.keyboard.press("Tab");
  await expect(second).toBeFocused();
  await expect(second).toHaveCSS("outline-style", "solid");
  await first.click();
  await expect(first).toHaveCSS("outline-style", "none");
});

test("a segmented control's tabs are one tab stop, the arrows select, and a disabled one is skipped", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=segmented-control--tabs&scheme=light");
  const views = page.getByRole("tablist", { name: "Agent" });
  await page.keyboard.press("Tab");
  await expect(views.getByRole("tab", { name: "Terminal" })).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(views.getByRole("tab", { name: "PRs" })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("tabpanel")).toHaveText("The prs panel.");
  await page.keyboard.press("Tab");
  expect(await read(page, "document.activeElement?.closest('[role=tablist]') ?? null")).toBeNull();

  await page.goto("/gallery.html?frame=segmented-control--disabled&scheme=light");
  await page.getByRole("tablist", { name: "Agent" }).getByRole("tab", { name: "Terminal" }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("tab", { name: "Task" })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("tab", { name: "PRs" })).toHaveAttribute("aria-disabled", "true");
});

/** Whether focus is in the page's radio group, read with no waiting. */
const inRadioGroup = async (page: Page) =>
  (await read(page, "document.activeElement?.closest('[role=radiogroup]') ?? null")) !== null;

test("a segmented control's radios are entered at the checked one, and Tab changes nothing", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=segmented-control--with-counts&scheme=light");
  const waiting = page.getByRole("radio", { name: "Waiting, 3", exact: true });
  await expect(waiting).toBeChecked();
  await page.keyboard.press("Tab");
  await expect(waiting).toBeFocused();
  await expect(waiting).toBeChecked();
  await page.keyboard.press("Tab");
  expect(await inRadioGroup(page)).toBe(false);
  await expect(waiting).toBeChecked();
  await page.keyboard.press("Shift+Tab");
  await expect(waiting).toBeFocused();
  await expect(waiting).toBeChecked();
  await expect(page.getByRole("radio", { name: "All, 12", exact: true })).not.toBeChecked();
});

test("a segmented control's radio picked by an arrow stays picked as Tab leaves and comes back", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=segmented-control--radio&scheme=light");
  const you = page.getByRole("radiogroup", { name: "Show" }).getByRole("radio", { name: "You" });
  await page.keyboard.press("Tab");
  await page.keyboard.press("ArrowRight");
  await expect(you).toBeChecked();
  await page.keyboard.press("Tab");
  expect(await inRadioGroup(page)).toBe(false);
  // Checked while focus is away too: coming back could pick it again and hide a change.
  await expect(you).toBeChecked();
  await page.keyboard.press("Shift+Tab");
  await expect(you).toBeFocused();
  await expect(you).toBeChecked();
});

test("a segmented control whose chosen radio is disabled is still reached by Tab", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=segmented-control--chosen-disabled&scheme=light");
  const show = page.getByRole("radiogroup", { name: "Show" });
  await expect(show.getByRole("radio", { name: "Waiting" })).toBeDisabled();
  await page.keyboard.press("Tab");
  await expect(show.getByRole("radio", { name: "All" })).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(show.getByRole("radio", { name: "You" })).toBeChecked();
});

test("a segmented control's arrows move and select, in all four directions, wrapping", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=segmented-control--radio&scheme=light");
  const show = page.getByRole("radiogroup", { name: "Show" });
  const radio = (name: string) => show.getByRole("radio", { name, exact: true });
  await page.keyboard.press("Tab");
  await expect(radio("All")).toBeFocused();
  for (const [key, name] of [
    ["ArrowRight", "You"],
    ["ArrowDown", "Agents"],
    ["ArrowUp", "You"],
    ["ArrowLeft", "All"],
    ["ArrowLeft", "Waiting"],
    ["ArrowRight", "All"],
    ["ArrowUp", "Waiting"],
    ["ArrowDown", "All"],
  ] as const) {
    await page.keyboard.press(key);
    await expect(radio(name), `${key} to ${name}`).toBeFocused();
    await expect(radio(name), `${key} to ${name}`).toBeChecked();
  }
});

test("a segmented control's arrows skip a disabled radio", async ({ page }) => {
  await page.goto("/gallery.html?frame=segmented-control--disabled&scheme=light");
  const show = page.getByRole("radiogroup", { name: "Show" });
  const radio = (name: string) => show.getByRole("radio", { name, exact: true });
  await expect(radio("Waiting")).toBeDisabled();
  await radio("All").focus();
  await page.keyboard.press("ArrowLeft");
  await expect(radio("Agents")).toBeChecked();
  await page.keyboard.press("ArrowRight");
  await expect(radio("All")).toBeChecked();
  await expect(radio("Waiting")).not.toBeChecked();
});

test("a dialog takes focus, closes on Escape, and gives focus back to its trigger; an alert waits", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=dialog--form&scheme=light");
  const form = page.getByRole("dialog", { name: "Start an agent" });
  await expect(form).toBeVisible();
  // React Aria moves focus in as it opens; read the focused element's dialog, with no waiting.
  await expect
    .poll(() =>
      read(
        page,
        "document.activeElement?.closest('[role=dialog]')?.getAttribute('aria-labelledby') ?? null",
      ),
    )
    .not.toBeNull();
  await page.keyboard.press("Escape");
  await expect(form).toHaveCount(0);

  await page.goto("/gallery.html?frame=dialog--alert&scheme=light");
  const alert = page.getByRole("alertdialog", { name: "Close this agent?" });
  // An alert dialog is described by what it asks about, and waits for an answer: a press outside
  // it leaves it open.
  await expect(alert).toBeVisible();
  await expect(alert).toHaveAccessibleDescription(
    "Its terminal ends, and what it was doing stops.",
  );
  await page.mouse.click(2, 2);
  await expect(alert).toBeVisible();
  await alert.getByRole("button", { name: "Close" }).click();
  await expect(alert).toHaveCount(0);

  // Pressed beside it as it opens, it keeps focus, so Escape at once still reaches it.
  await page.goto("/gallery.html?frame=confirm-dialog--message&scheme=light");
  const ask = page.getByRole("button", { name: "Close agent" }).first();
  await ask.click();
  const confirm = page.getByRole("alertdialog", { name: "Close this agent?" });
  await expect(confirm).toBeVisible();
  await expect(confirm).toHaveAccessibleDescription(
    "Its terminal ends, and what it was doing stops.",
  );
  // A press on the bare page, where one lands before the overlay can be hit, moves no focus. A
  // real one there can't be timed, so its mousedown is sent, and its default is what is read.
  expect(
    await read(
      page,
      "[document.body, document.documentElement].map((e) => e.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true })))",
    ),
  ).toEqual([false, false]);
  await page.mouse.click(2, 2);
  await page.keyboard.press("Escape");
  await expect(confirm).toHaveCount(0);
  await expect(ask).toBeFocused();

  await page.goto("/gallery.html?frame=dialog--trigger&scheme=light");
  const trigger = page.getByRole("button", { name: "Agent" });
  await trigger.click();
  await expect(page.getByRole("dialog", { name: "Start an agent" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(trigger).toBeFocused();
});

test("a field in a popover opened from a dialog takes focus, and its text a selection", async ({
  page,
}) => {
  // The dialog keeps focus from a press where nothing can take it; a popover of its own is not
  // such a place.
  await page.goto("/gallery.html?frame=dialog--with-overlays&scheme=light");
  const dialog = page.getByRole("dialog", { name: "Arrange the fleet" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Filter" }).click();
  const field = page
    .getByRole("dialog", { name: "Filter the fleet" })
    .getByRole("textbox", { name: "Name" });
  await field.click();
  await expect(field).toBeFocused();
  await field.dblclick();
  expect(
    await read(
      page,
      "(() => { const e = document.activeElement; return e instanceof HTMLInputElement ? e.value.slice(e.selectionStart ?? 0, e.selectionEnd ?? 0) : null; })()",
    ),
  ).toBe("reviewer");
});

test("a drag over the attach command selects only what it crosses, and Tab all of it", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=agent-details--attachable&scheme=light");
  const command = page.getByRole("textbox", { name: "Attach command" });
  const whole = await command.innerText();
  const selected = () => read(page, "getSelection()?.toString()");
  // The drag comes first: a press on text already selected starts dragging that text. The key
  // before it makes the keyboard the last thing used.
  await page.keyboard.press("Tab");
  await expect(command).not.toBeFocused();
  expect(await selected()).toBe("");
  const box = await command.boundingBox();
  const [x, y] = [box?.x ?? 0, (box?.y ?? 0) + 8];
  await page.mouse.move(x + 1, y);
  await page.mouse.down();
  await page.mouse.move(x + 50, y, { steps: 5 });
  await page.mouse.up();
  await expect(command).toBeFocused();
  expect(await selected()).toMatch(/^bazhen( t?)?$/);

  await page.getByRole("link", { name: "lark-lead" }).focus();
  await page.keyboard.press("Tab");
  await expect(command).toBeFocused();
  expect(await selected()).toBe(whole);
});

test("a dialog's long body scrolls inside it, and the page doesn't", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/gallery.html?frame=dialog--long-body&scheme=light");
  const dialog = page.getByRole("dialog", { name: "What this changes" });
  await expect(dialog.getByRole("button", { name: "Done" })).toBeInViewport();
  const box = await dialog.boundingBox();
  expect(box === null ? Infinity : box.y + box.height).toBeLessThanOrEqual(844);
  expect(await read(page, "document.scrollingElement.scrollHeight")).toBeLessThanOrEqual(844);
  // Nothing in it takes focus, so the body does, and the keyboard scrolls it.
  const body = dialog.locator(".dialog-body");
  await expect(body).toHaveAttribute("tabindex", "0");
  await body.focus();
  await page.keyboard.press("End");
  await expect.poll(() => body.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);

  // A body that fits is no tab stop.
  await page.goto("/gallery.html?frame=dialog--form&scheme=light");
  await expect(page.getByRole("dialog").locator(".dialog-body")).not.toHaveAttribute("tabindex");
});

for (const [long, story, where] of [
  ["project", "long-project", ".need-meta"],
  ["task", "tasks", ".need-task"],
] as const) {
  test(`a need wraps a ${long} with nowhere to break inside its card, 390 wide`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`/gallery.html?frame=need-row--${story}&scheme=light`);
    const lines = page.locator(`[data-need] ${where}`);
    await expect(lines).toHaveCount(2);
    // How far each part of the line reaches past the line's own right edge, in whole pixels.
    const spills = await lines.evaluateAll((all) =>
      all.map((line) => {
        const right = line.getBoundingClientRect().right;
        return [...line.children].map((part) =>
          Math.max(0, Math.ceil(part.getBoundingClientRect().right - right)),
        );
      }),
    );
    expect(spills.flat().filter((spill) => spill > 0)).toEqual([]);
    expect(await read(page, "document.scrollingElement.scrollWidth")).toBeLessThanOrEqual(390);
  });
}

// A page's own width, one beside the rail of a tablet and of a small window, and a phone's.
for (const width of [1280, 868, 528, 390]) {
  test(`a closed row keeps its width and room for each of its parts, whatever their length, ${String(width)} wide`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 844 });
    await page.goto("/gallery.html?frame=need-row--closed-at-length&scheme=light");
    const rows = page.locator("[data-closed]");
    await expect(rows).toHaveCount(4);
    const wrong = await rows.evaluateAll((all) =>
      all.flatMap((row) => {
        const { right } = row.getBoundingClientRect();
        const found = [...row.children].flatMap((part) => {
          const box = part.getBoundingClientRect();
          return [
            ...(box.right > right ? [`${part.className} is past the row's end`] : []),
            ...(box.width < 50 ? [`${part.className} is ${String(box.width)}px wide`] : []),
          ];
        });
        const how = row.querySelector(".need-closed-how")?.getBoundingClientRect().height ?? 0;
        return how > 0 && how < 30 ? found : [...found, `how it closed is ${String(how)}px high`];
      }),
    );
    expect(wrong).toEqual([]);
    expect(await read(page, "document.scrollingElement.scrollWidth")).toBeLessThanOrEqual(width);
  });
}

for (const size of SIZES) {
  test(`a question's reply is as wide as its card's inside and named for its agent, ${String(size.width)} wide`, async ({
    page,
  }) => {
    await page.setViewportSize(size);
    await page.goto("/gallery.html?frame=need-row--questions&scheme=light");
    const cards = page.locator("[data-need]");
    await expect(cards).toHaveCount(2);
    // The box's left and right edges against those of the card's inside, in whole pixels.
    const gaps = await cards.evaluateAll((all) =>
      all.map((card) => {
        const box = card.querySelector("textarea")?.getBoundingClientRect();
        const { left, right } = card.getBoundingClientRect();
        const style = card.ownerDocument.defaultView?.getComputedStyle(card);
        if (box === undefined || style === undefined) return ["no box"];
        const { paddingLeft, paddingRight, borderLeftWidth, borderRightWidth } = style;
        return [
          Math.round(box.left - left - parseFloat(paddingLeft) - parseFloat(borderLeftWidth)),
          Math.round(right - box.right - parseFloat(paddingRight) - parseFloat(borderRightWidth)),
        ];
      }),
    );
    expect(gaps).toEqual([
      [0, 0],
      [0, 0],
    ]);
    await expect(cards.first().getByRole("textbox")).toHaveAccessibleName(
      "Your answer to agent lark-3",
    );
    expect(await read(page, "document.scrollingElement.scrollWidth")).toBeLessThanOrEqual(
      size.width,
    );
  });
}

test("a sheet is named by its heading, and its close button and Escape close it", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=sheet--end&scheme=light");
  const sheet = page.getByRole("dialog", { name: "Details" });
  await expect(sheet).toBeVisible();
  // Where motion is on it slides in. Playwright clicks a moving button by scrolling it into view
  // at forced alignments, which in the sheet's scroller, twice the window's width, can scroll the
  // sheet to where it closes. A person presses the button where it is, so it waits for that.
  const size = page.viewportSize() ?? { width: 0, height: 0 };
  await expect
    .poll(async () => offEdge(await sheet.boundingBox(), "right", size))
    .toBeLessThanOrEqual(1);
  await sheet.getByRole("button", { name: "Close" }).click();
  await expect(sheet).toHaveCount(0);

  await page.goto("/gallery.html?frame=sheet--start&scheme=light");
  await expect(page.getByRole("dialog", { name: "Fleet" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Fleet" })).toHaveCount(0);
});

/**
 * How far a sheet's box is from the window's edge it rests at. A sheet at rest may be a fraction
 * of a pixel short of it, so callers allow 1.
 */
function offEdge(
  box: { x: number; y: number; width: number; height: number } | null,
  edge: "left" | "right" | "bottom",
  size: { width: number; height: number },
): number {
  if (box === null) return Infinity;
  const at = { right: box.x + box.width, left: box.x, bottom: box.y + box.height }[edge];
  return Math.abs(at - { right: size.width, left: 0, bottom: size.height }[edge]);
}

const sheetEdges = [
  ["sheet--end", "right"],
  ["sheet--start", "left"],
  ["sheet--bottom", "bottom"],
] as const;

test("under reduced motion a sheet is at its edge as it opens, with no slide", async ({ page }) => {
  const size = { width: 1280, height: 800 };
  await page.setViewportSize(size);
  await page.emulateMedia({ reducedMotion: "reduce" });
  for (const [id, edge] of sheetEdges) {
    await page.goto(`/gallery.html?frame=${id}&scheme=light`);
    await expect(page.locator("html"), id).toHaveAttribute("data-story", "ready");
    // Read once, with no waiting: a sheet still sliding in is off its edge here.
    const box = await page.getByRole("dialog").boundingBox();
    expect(offEdge(box, edge, size), `${id}: its ${edge} edge`).toBeLessThanOrEqual(1);
  }
});

test("Tab pressed as a sheet slides leaves it neither off the window nor on it once closed", async ({
  page,
}) => {
  const size = { width: 1280, height: 800 };
  await page.setViewportSize(size);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  for (const [id, edge] of sheetEdges) {
    await page.goto(`/gallery.html?frame=${id}&scheme=light`);
    const sheet = page.getByRole("dialog");
    await expect(sheet, id).toHaveCount(1);
    // A keyboard opens it and tabs on at once: the key lands while it is still off its edge.
    expect(offEdge(await sheet.boundingBox(), edge, size), `${id}: still sliding`).toBeGreaterThan(
      1,
    );
    await page.keyboard.press("Tab");
    await expect
      .poll(
        async () => offEdge(await sheet.boundingBox(), edge, size),
        `${id}: at its ${edge} edge`,
      )
      .toBeLessThanOrEqual(1);
    // The Tab was kept, not dropped: focus is in the sheet, on it or on its button.
    await expect
      .poll(
        () =>
          read(
            page,
            "document.activeElement?.closest('[role=dialog]')?.getAttribute('aria-labelledby') ?? null",
          ),
        id,
      )
      .not.toBeNull();

    await page.keyboard.press("Tab");
    await expect(sheet.getByRole("button", { name: "Close" }), id).toBeFocused();
    await page.keyboard.press("Enter");
    for (let i = 0; i < 3; i++) await page.keyboard.press("Tab");
    await expect(sheet, `${id}: closed`).toHaveCount(0);
  }
});

/**
 * Gives a sheet a field at its end as it comes, puts focus there while it still slides in, and
 * shortens what the user sees to 508px as the app does for a soft keyboard. Answers where the sheet
 * was then, and where it and the field are once all is still.
 */
const TYPED_IN_AS_IT_SLIDES = `(async () => {
  const frame = () => new Promise(requestAnimationFrame);
  let body = null;
  while (body === null) {
    await frame();
    body = document.querySelector(".sheet-body");
  }
  const field = document.createElement("textarea");
  const above = document.createElement("div");
  above.style.blockSize = "900px";
  body.append(above, field);
  const scroller = document.querySelector("[data-sheet-scroll]");
  while (scroller.scrollTop < 50) await frame();
  const from = scroller.scrollTop;
  field.focus({ preventScroll: true });
  const root = document.documentElement;
  root.style.setProperty("--app-top", "0px");
  root.style.setProperty("--app-height", "508px");
  root.toggleAttribute("data-keyboard", true);
  for (let i = 0; i < 90; i++) await frame();
  const end = scroller.scrollHeight - scroller.clientHeight;
  const { top, bottom } = field.getBoundingClientRect();
  return {
    wasSliding: from < end - 1,
    isOpen: field.isConnected && Math.abs(scroller.scrollTop - end) <= 1,
    isInSight: top > 0 && bottom > 0 && bottom <= 508,
  };
})()`;

test("a soft keyboard that comes as a sheet slides in lets it arrive, its field in sight", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.addInitScript(`globalThis.typedIn = ${TYPED_IN_AS_IT_SLIDES}`);
  await page.goto("/gallery.html?frame=sheet--bottom&scheme=light");
  expect(await read(page, "globalThis.typedIn")).toEqual({
    wasSliding: true,
    isOpen: true,
    isInSight: true,
  });
});

test("a search field's clear button and Escape empty it, and an Escape in it empty goes on", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=search-field--states&scheme=light");
  const field = page.getByRole("searchbox", { name: "Filter agents" });
  const clear = page
    .locator(".search-field", { has: field })
    .getByRole("button", { name: "Clear" });
  await expect(field).toHaveValue("shell");
  await clear.click();
  await expect(field).toHaveValue("");
  await expect(clear).toBeHidden();
  // Counts the Escapes that reach the window, past the field.
  await page.evaluate(`document.body.dataset.escapes = "0";
    addEventListener("keydown", (event) => {
      if (event.key === "Escape") document.body.dataset.escapes = String(+document.body.dataset.escapes + 1);
    });`);
  await field.fill("dock");
  await field.press("Escape");
  await expect(field).toHaveValue("");
  await expect(page.locator("body")).toHaveAttribute("data-escapes", "0");
  await field.press("Escape");
  await expect(page.locator("body")).toHaveAttribute("data-escapes", "1");
  await expect(page.getByRole("searchbox", { name: "Filter tasks" })).toBeVisible();
});

test("the theme switch's story leaves the frame's scheme and the device's theme alone", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=theme-switch--choice&scheme=light");
  await page.getByText("Dark", { exact: true }).click();
  await expect(page.getByRole("radio", { name: "Dark" })).toBeChecked();
  expect(await read(page, "document.documentElement.dataset.theme")).toBe("light");
  expect(await read(page, "localStorage.getItem('bazhen.theme')")).toBeNull();
});

test("a menu reports the item picked by its id, and closes", async ({ page }) => {
  await page.goto("/gallery.html?frame=menu--actions&scheme=light");
  const menu = page.getByRole("menu", { name: "Agent" });
  await expect(menu.getByRole("menuitem", { name: "Relaunch" })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  await menu.getByRole("menuitem", { name: "Copy attach command" }).click();
  await expect(menu).toBeHidden();
  await expect(page.getByText("picked: copy-attach")).toBeVisible();
});

test("a menu opens from the keyboard, moves with the arrows, and Escape gives focus back", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=menu--actions&scheme=light");
  const trigger = page.getByRole("button", { name: "Agent" });
  const menu = page.getByRole("menu", { name: "Agent" });
  // The story opens it; close it so the trigger opens it from the keyboard.
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await trigger.focus();
  await page.keyboard.press("Enter");
  await expect(menu.getByRole("menuitem", { name: "Rename" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "Copy attach command" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await expect(trigger).toBeFocused();
});

test("a menu item's key is read as words, as the item's shortcut", async ({ page }) => {
  await page.goto("/gallery.html?frame=menu--actions&scheme=light");
  await expect(page.getByRole("menuitem", { name: "Rename" })).toHaveAccessibleDescription(
    "Control Shift R",
  );
});

test("a menu item whose chord an app refuses is drawn without it, and the menu works", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=menu--refused-chord&scheme=light");
  const menu = page.getByRole("menu", { name: "Shell" });
  await expect(menu.getByRole("menuitem", { name: "New shell" })).toHaveAccessibleDescription(
    "Control Shift T",
  );
  const close = menu.getByRole("menuitem", { name: "Close shell" });
  await expect(close).toHaveAccessibleDescription("");
  await close.click();
  await expect(menu).toBeHidden();
  await expect(page.getByText("picked: close")).toBeVisible();
});

test("a button's key is read as words describing it, and leaves the label its name", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=button--with-kbd&scheme=light");
  const search = page.getByRole("button", { name: "Search", exact: true });
  await expect(search).toHaveCount(5);
  for (const button of await search.all()) {
    await expect(button).toHaveAccessibleDescription("Control Shift K");
  }
});

test("a button whose chord an app refuses is drawn without it", async ({ page }) => {
  await page.goto("/gallery.html?frame=button--with-kbd&scheme=light");
  const close = page.getByRole("button", { name: "Close shell", exact: true });
  await expect(close).toHaveAccessibleDescription("");
  await expect(close.locator(".kbd")).toHaveCount(0);
});

test("a list's button stays where it is as it opens in a page's head", async ({ page }) => {
  await drawn(page, "notebook--all-projects", "light");
  const button = page.getByRole("button", { name: "Kind: Everything" });
  const closed = await button.boundingBox();
  await button.click();
  await expect(page.getByRole("listbox", { name: "Kind" })).toBeVisible();
  expect(await button.boundingBox()).toEqual(closed);
});

for (const [what, story] of [
  ["menu", "menu--actions"],
  ["popover", "popover--open"],
] as const) {
  test(`a button stays where it is while the ${what} it opened is open`, async ({ page }) => {
    await page.goto(`/gallery.html?frame=${story}&scheme=light`);
    const button = page.locator("button[aria-expanded=true]");
    await expect(button).toHaveCount(1);
    const open = await button.boundingBox();
    await page.keyboard.press("Escape");
    await expect(button).toHaveCount(0);
    expect(await page.locator("button[aria-expanded=false]").boundingBox()).toEqual(open);
  });
}

/** Where the dialog is, and its button `name` in it. */
const placesOf = async (page: Page, name: string) => [
  await page.locator(".modal").boundingBox(),
  await page.getByRole("button", { name, exact: true }).boundingBox(),
];

for (const size of [...SIZES, { width: 820, height: 1180 }]) {
  const wide = `${String(size.width)} wide`;

  test(`a press that leaves a field with a mistake arrives, as Create project stays under it, ${wide}`, async ({
    page,
  }) => {
    await page.setViewportSize(size);
    await drawn(page, "new-project--empty", "light");
    await page.getByLabel("Name", { exact: true }).fill("willow");
    await page.getByLabel("Folder", { exact: true }).fill("~/willow");
    const letters = page.getByLabel("Letters for short IDs");
    await letters.fill("1");
    const before = await placesOf(page, "Create project");
    // At its top edge, which a button that went down would leave.
    await page
      .getByRole("button", { name: "Create project" })
      .click({ position: { x: 20, y: 3 }, delay: 100 });
    await expect(page.getByRole("alert")).toHaveText("Use 2 to 4 letters, A to Z.");
    // The press goes to the first field with a mistake.
    await expect(letters).toBeFocused();
    expect(await placesOf(page, "Create project")).toEqual(before);
  });

  test(`a press that leaves a folder that isn't there arrives, as Open shell stays under it, ${wide}`, async ({
    page,
  }) => {
    await page.setViewportSize(size);
    await drawn(page, "other-folder--not-there", "light");
    const folder = page.getByLabel("Folder", { exact: true });
    // Typed again, it is known not to be there, and that is said only once it is left.
    await folder.fill("~/elsewhere");
    await folder.fill("~/nowhere");
    await expect(page.getByRole("alert")).toHaveCount(0);
    const before = await placesOf(page, "Open shell");
    await page
      .getByRole("button", { name: "Open shell" })
      .click({ position: { x: 20, y: 3 }, delay: 100 });
    await expect(page.getByRole("alert")).toHaveText("~/nowhere does not exist");
    // The shell is asked for, and the story never answers.
    await expect(page.getByRole("button", { name: "Cancel" })).toBeDisabled();
    expect(await placesOf(page, "Open shell")).toEqual(before);
  });
}

test("a list to choose from marks what is chosen, and its button says another once picked", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=select--open&scheme=light");
  const list = page.getByRole("listbox", { name: "Sort" });
  await expect(list.getByRole("option", { name: "Recent" })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await list.getByRole("option", { name: "Name" }).click();
  await expect(list).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Sort: Name", exact: true })).toBeFocused();
});

test("a choice that can't be used is reached by the arrows, says why, and isn't taken", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=select--notes&scheme=light");
  await expect(page.getByRole("option", { name: "Codex" })).toBeFocused();
  await page.keyboard.press("End");
  const old = page.getByRole("option", { name: "old-gateway" });
  await expect(old).toBeFocused();
  await expect(old).toBeDisabled();
  await expect(old).toHaveAccessibleDescription(/^Can't be used: /);
  await page.keyboard.press("Enter");
  await old.click({ force: true });
  await expect(old).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Start with: Codex" })).toBeFocused();
});

for (const size of [...SIZES, { width: 820, height: 1180 }]) {
  test(`the start form keeps its size and its fields their places as a list opens over it, ${String(size.width)} wide`, async ({
    page,
  }) => {
    await page.setViewportSize(size);
    await drawn(page, "start-an-agent--more", "light");
    const dialog = page.getByRole("dialog", { name: "Start an agent" });
    const fields = dialog.locator(".select > button");
    // By name, as each is to be opened over those that follow it.
    const labels = ["Project", "Start with", "Model", "Effort"];
    await expect(fields).toHaveText(labels.map((label) => new RegExp(`^${label}: `)));
    const places = () =>
      dialog.evaluate((form) =>
        [
          form,
          ...form.querySelectorAll(
            ".dialog-body, .dialog-actions, .select, .select > button, label",
          ),
        ].map((one) => {
          const { x, y, width, height } = one.getBoundingClientRect();
          return [x, y, width, height].map(Math.round);
        }),
      );
    for (const field of await fields.all()) {
      await field.scrollIntoViewIfNeeded();
      const closed = await places();
      await field.click();
      const list = page.getByRole("listbox");
      await expect(list).toBeInViewport({ ratio: 1 });
      expect(await places()).toEqual(closed);
      const [over, button] = [
        await page.locator(".select-popover").boundingBox(),
        await field.boundingBox(),
      ];
      expect(Math.abs((over?.width ?? 0) - (button?.width ?? 0))).toBeLessThanOrEqual(1);
      await page.keyboard.press("Escape");
      await expect(list).toHaveCount(0);
      await expect(field).toBeFocused();
    }
  });
}

test("the start form keeps its size whatever it starts with", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1100 });
  const sizes: unknown[] = [];
  for (const story of ["empty", "more", "launcher", "connect", "new-there", "sessions-there"]) {
    await drawn(page, `start-an-agent--${story}`, "light");
    const box = await page.locator(".modal").boundingBox();
    sizes.push([box?.y, box?.height]);
  }
  expect(sizes).toEqual(sizes.map(() => sizes[0]));
});

test("the list of projects to switch to keeps its height as it is narrowed", async ({ page }) => {
  await drawn(page, "project-switcher--open", "light");
  const dialog = page.getByRole("dialog");
  const before = await dialog.boundingBox();
  await dialog.getByRole("searchbox", { name: "Filter projects" }).fill("willow");
  await expect(dialog.getByRole("listitem")).toHaveCount(1);
  expect(await dialog.boundingBox()).toEqual(before);
});

for (const size of SIZES) {
  test(`a page's list of projects keeps its size and place as it is narrowed, ${String(size.width)} wide`, async ({
    page,
  }) => {
    await page.setViewportSize(size);
    await drawn(page, "project-switch--twenty", "light");
    const filter = page.getByRole("combobox", { name: "Filter projects" });
    const box = () => page.locator(".select-popover").boundingBox();
    const before = await box();
    await filter.fill("quince");
    await expect(page.getByRole("option")).toHaveCount(1);
    expect(await box()).toEqual(before);
    await filter.fill("");
    await expect(page.getByRole("option")).not.toHaveCount(1);
    expect(await box()).toEqual(before);
  });
}

test("a press outside closes the list and not the form under it", async ({ page }) => {
  await page.goto("/gallery.html?frame=select--filtered&scheme=light");
  await expect(page.getByRole("listbox")).toBeVisible();
  await page.mouse.click(4, 4);
  await expect(page.getByRole("listbox")).toHaveCount(0);
  await expect(page.getByRole("dialog", { name: "Start an agent" })).toBeVisible();
});

test("with a soft keyboard up, a list and its filter stay over it, and keep their place as it narrows", async ({
  page,
}) => {
  await softKeyboard(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/gallery.html?frame=select--filtered&scheme=light");
  const filter = page.getByRole("combobox", { name: "Filter projects" });
  await filter.click();
  await page.evaluate("bazhenKeyboard(336)");
  const popover = page.locator(".select-popover");
  const box = async () => {
    const at = await popover.boundingBox();
    return { top: at?.y ?? -1, bottom: (at?.y ?? 0) + (at?.height ?? Infinity) };
  };
  await expect.poll(async () => (await box()).bottom).toBeLessThanOrEqual(844 - 336);
  const before = await box();
  expect(before.top).toBeGreaterThanOrEqual(0);
  await page.keyboard.type("project-30");
  await expect(page.getByRole("option")).toHaveCount(1);
  expect(await box()).toEqual(before);
});

test("a tooltip describes its control and leaves the control its own name", async ({ page }) => {
  await page.goto("/gallery.html?frame=tooltip--open&scheme=light");
  await expect(page.getByRole("tooltip")).toHaveText("Close agent");
  await expect(
    page.getByRole("button", { name: "Close agent", exact: true }),
  ).toHaveAccessibleDescription("Close agent");
});

test("a popover is a dialog named by its heading", async ({ page }) => {
  await page.goto("/gallery.html?frame=popover--open&scheme=light");
  await expect(page.getByRole("dialog", { name: "Attach from a terminal" })).toBeVisible();
});

test("F6 reaches the toasts, a landmark of their own", async ({ page }) => {
  await page.goto("/gallery.html?frame=toast--message&scheme=light");
  // React Aria names it with its count: "1 notification".
  const region = page.getByRole("region", { name: /notification/ });
  await expect(region).toBeVisible();
  await page.keyboard.press("F6");
  await expect(region.and(page.locator(":focus-within"))).toHaveCount(1);
});

test("a toast is read out politely, and a failure at once", async ({ page }) => {
  await page.goto("/gallery.html?frame=toast--message&scheme=light");
  await expect(page.getByRole("status")).toHaveText("Copied the attach command");
  await page.goto("/gallery.html?frame=toast--failure&scheme=light");
  await expect(page.getByRole("alert")).toHaveText("Couldn't copy the attach command");
});

test("a toast's action runs once and closes the toast", async ({ page }) => {
  await page.goto("/gallery.html?frame=toast--with-action&scheme=light");
  const toast = page.getByRole("alertdialog", { name: "Closed reviewer" });
  await toast.getByRole("button", { name: "Undo" }).click();
  await expect(toast).toBeHidden();
  await expect(page.getByText("undone: 1")).toBeVisible();
});

test("a failure is read out at once, its message in bold and its detail after it", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=toast--failure-with-retry&scheme=light");
  const alert = page.getByRole("alert");
  await expect(alert).toHaveText(
    "Couldn't start reviewer. The daemon refused the launch: no start slot is free.",
  );
  await expect(alert.locator("strong")).toHaveText("Couldn't start reviewer.");
});

test("a failure's retry runs once and closes it, and its close button is named", async ({
  page,
}) => {
  await page.goto("/gallery.html?frame=toast--failure-with-retry&scheme=light");
  const toast = page.getByRole("alertdialog", { name: /^Couldn't start reviewer\./ });
  await expect(toast.getByRole("button", { name: "Close" })).toBeVisible();
  await toast.getByRole("button", { name: "Retry" }).click();
  await expect(toast).toBeHidden();
  await expect(page.getByText("retried: 1")).toBeVisible();
});

test("a toast's close button closes it", async ({ page }) => {
  await page.goto("/gallery.html?frame=toast--message&scheme=light");
  const toast = page.getByRole("alertdialog", { name: "Copied the attach command" });
  await toast.getByRole("button", { name: "Close" }).click();
  await expect(toast).toBeHidden();
});

/** The terminal's screen as text, in a story that draws one. */
const terminalScreen = (page: Page) =>
  read(page, "globalThis.bazhenViews?.term_story?.screen() ?? ''");

/** What a story's view sent, a Down key as ↓, with `<engage>` where it asked for the lease. */
const sentInStory = (page: Page) =>
  read(page, "globalThis.storySent.join('').replaceAll('\\u001b[B', '↓')");

test("a click in a terminal driven elsewhere takes it over with no key, telling its program of focus once", async ({
  page,
}) => {
  await drawn(page, "terminal--driven-elsewhere", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  const driven = terminal.getByText("Driven from Phone · 34×12").first();
  await expect(driven).toBeVisible();
  await terminal.locator(".xterm-screen").click();
  await expect(terminal.locator(".xterm-helper-textarea")).toBeFocused();
  await expect(terminal.getByText("api", { exact: true })).toBeVisible();
  await expect(terminal.getByText(/Driven from Phone/)).toHaveCount(0);
  await page.keyboard.press("q");
  await expect.poll(() => terminalScreen(page)).toMatch(/\$ q\s*$/);
  // Its program asked for focus reports, and focus came while this view couldn't report it.
  expect(await sentInStory(page)).toBe("<engage>\u001b[Iq");
});

/** Has the story's program write `text` to the clipboard `after` ms from now, and waits for it. */
const copiesInStory = async (page: Page, text: string, after = 0) => {
  const osc = `\u001b]52;c;${Buffer.from(text).toString("base64")}\u0007`;
  // By the page's own word: the browser takes a script Playwright runs, as a poll does, for a press.
  const printed = page.waitForEvent("console", (said) => said.text() === `printed ${text}`);
  await read(
    page,
    `void setTimeout(() => {
      globalThis.storyPrints(${JSON.stringify(osc)});
      setTimeout(() => console.log(${JSON.stringify(`printed ${text}`)}), 500);
    }, ${after})`,
  );
  await printed;
};

test("what a program copies as a drag ends is in the clipboard, and what it copies too late is offered, the terminal keeping its focus", async ({
  browser,
}) => {
  const context = await browser.newContext({ permissions: ["clipboard-read", "clipboard-write"] });
  const page = await context.newPage();
  await drawn(page, "terminal--driving", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  const screen = terminal.locator(".xterm-screen");
  const input = terminal.locator(".xterm-helper-textarea");
  const offer = terminal.getByRole("button", { name: "Copy", exact: true });
  const clipboard = () => read(page, "navigator.clipboard.readText()");
  await screen.hover({ position: { x: 20, y: 20 } });
  await page.mouse.down();
  await screen.hover({ position: { x: 120, y: 20 } });
  await page.mouse.up();
  await copiesInStory(page, "dragged");
  await expect.poll(clipboard).toBe("dragged");
  await expect(offer).toHaveCount(0);

  await screen.click();
  // Chromium lets a page write for five seconds after a press.
  await copiesInStory(page, "late", 6000);
  await expect(terminal.getByText("Not copied yet: “late”")).toBeVisible();
  await expect(input).toBeFocused();
  expect(await clipboard()).toBe("dragged");
  await offer.click();
  await expect.poll(clipboard).toBe("late");
  await expect(offer).toHaveCount(0);
  await expect(input).toBeFocused();
  await context.close();
});

test("in Safari, what a program copies as a drag ends is in the clipboard by a copy asked for at the press, and a click that copies nothing leaves the clipboard alone", async ({
  browser,
}) => {
  const context = await browser.newContext({ permissions: ["clipboard-read", "clipboard-write"] });
  const page = await context.newPage();
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  // This browser only says it is Safari, long after a press: its clipboard still is Chromium's.
  await page.addInitScript(`
    Object.defineProperty(Navigator.prototype, "vendor", { value: "Apple Computer, Inc." });
    Object.defineProperty(UserActivation.prototype, "isActive", { value: false });
  `);
  await drawn(page, "terminal--driving", "dark");
  await read(page, "globalThis.storyPrints('\\x1b[?1002h\\x1b[?1006h')");
  const terminal = page.getByRole("region", { name: "api shell" });
  const screen = terminal.locator(".xterm-screen");
  const clipboard = () => read(page, "navigator.clipboard.readText()");
  await screen.hover({ position: { x: 20, y: 20 } });
  await page.mouse.down();
  await screen.hover({ position: { x: 120, y: 20 } });
  await page.mouse.up();
  await copiesInStory(page, "dragged");
  await expect.poll(clipboard).toBe("dragged");

  await screen.click();
  await copiesInStory(page, "late", 6000);
  await expect(terminal.getByText("Not copied yet: “late”")).toBeVisible();
  expect(await clipboard()).toBe("dragged");
  expect(errors).toEqual([]);
  await context.close();
});

/** A terminal's one edge, in px. */
const EDGE = 8;

for (const [device, options] of [
  ["a phone", { hasTouch: true, isMobile: true, viewport: { width: 393, height: 852 } }],
  ["a computer", { viewport: { width: 1280, height: 800 } }],
] as const) {
  test(`a terminal on ${device} has every column and row that fits within its edge of ${EDGE}px`, async ({
    browser,
  }) => {
    const page = await (await browser.newContext(options)).newPage();
    await drawn(page, "terminal--driving", "dark");
    await expect.poll(() => terminalScreen(page)).toMatch(/routes/);
    const { grid, fits, edge } = await page.evaluate<{
      grid: string;
      fits: string;
      edge: number[];
    }>(`(() => {
      const grid = globalThis.bazhenViews.term_story.grid();
      const [cols, rows] = grid.split("x").map(Number);
      const host = document.querySelector(".terminal-host").getBoundingClientRect();
      const text = document.querySelector(".xterm-screen").getBoundingClientRect();
      const fit = (room, cell) => Math.floor((room - 2 * ${EDGE}) / cell + 0.001);
      return {
        grid,
        fits: [fit(host.width, text.width / cols), fit(host.height, text.height / rows)].join("x"),
        edge: [text.left - host.left, text.top - host.top],
      };
    })()`);
    expect({ grid, edge }).toEqual({ grid: fits, edge: [EDGE, EDGE] });
    await page.context().close();
  });
}

test("an agent's head starts where its terminal's text does", async ({ page }) => {
  await drawn(page, "agent-screen--running", "dark");
  const starts = await page.evaluate<number[]>(`[".terminal-head > :first-child", ".xterm-screen"]
    .map((part) => document.querySelector(part).getBoundingClientRect().left)`);
  expect(starts[0]).toBe(starts[1]);
});

for (const input of ["fine", "coarse"]) {
  test(`the words of a row in the rail, and of the head over a terminal, stand on one baseline, its pictures centred on them, with ${input} input`, async ({
    page,
  }) => {
    for (const story of [
      "rail-fleet--all-projects",
      "fleet-list--in-the-background",
      "agent-line--remote",
      "shell-list--lifecycle",
      "terminal-head--lamps",
      "terminal-head--long-and-driven",
    ]) {
      await drawn(page, story, "light", input);
      // How far each text's baseline, and each picture's middle, is from where the row's first text
      // has them, in px. A box of no size stands on the baseline of the text it is put into.
      const off = await page.evaluate<{
        rows: number;
        words: number[];
        pictures: number[];
      }>(`(() => {
        const box = (of) => of.getBoundingClientRect();
        const baseline = (text) => {
          const at = document.createElement("span");
          at.style.cssText = "display: inline-block; inline-size: 0; block-size: 0";
          text.prepend(at);
          const { bottom } = box(at);
          at.remove();
          return bottom;
        };
        const middle = (of) => (box(of).top + box(of).bottom) / 2;
        const isShown = (of) => box(of).width > 0;
        // One that gave way whole is on its box's second row, which is hidden.
        const isIn = (of) => {
          const cut = of.closest(".agent-line-preset, .agent-line-project");
          return cut === null || box(of).top < box(cut).bottom - 1;
        };
        const rows = [
          [".agent-line-head", ".agent-line-title, .agent-line-who > span > span > span, .remote-tag",
            ".agent-line-delta", ".lamp, .preset-icon, .pin-mark, .pin-mark-unpin .icon"],
          [".agent-line-foot", ".agent-line-word, .agent-line-left, .agent-line-model, .meter-figure",
            null, ".meter-track"],
          [".shell-line", ".shell-line-open, .shell-line-age", null, ".lamp"],
          [".terminal-head", ".terminal-head-name, .terminal-head-sub, .terminal-head-driven", null, ".lamp"],
        ].flatMap(([row, words, last, pictures]) =>
          [...document.querySelectorAll(row)].map((one) => ({
            words: [...[...one.querySelectorAll(words)].filter(isShown).filter(isIn),
              ...(last === null ? [] : one.querySelectorAll(last))],
            pictures: [...one.querySelectorAll(pictures)].filter(isShown),
          })));
        return {
          rows: rows.length,
          words: rows.flatMap(({ words: [first, ...rest] }) =>
            rest.map((text) => baseline(text) - baseline(first))),
          pictures: rows.flatMap(({ words: [first], pictures }) =>
            pictures.map((picture) => middle(picture) - middle(first))),
        };
      })()`);
      expect(Math.min(off.rows, off.words.length), story).toBeGreaterThan(0);
      expect(new Set(off.words), story).toEqual(new Set([0]));
      // A row's first box has its capitals in the middle, to half a pixel.
      expect(Math.max(...off.pictures.map(Math.abs)), story).toBeLessThanOrEqual(0.5);
    }
  });
}

for (const { what, story, row, count } of [
  { what: "what was written", story: "all-projects", row: ".written-row", count: 8 },
  { what: "what a search found", story: "found", row: ".search-result", count: 5 },
]) {
  for (const size of SIZES) {
    test(`titles of ${what} start in one line, a folder's as a task's, ${String(size.width)} wide`, async ({
      page,
    }) => {
      await page.setViewportSize(size);
      await drawn(page, `notebook--${story}`, "light");
      // On a phone, the words a search found are under the number too, for their length.
      const under = `.task-row-under, .file-kind${size.width < 600 ? "" : ", .search-where"}`;
      // Where each row's title and what is under it start, in whole pixels.
      const starts = await page
        .locator(row)
        .evaluateAll(
          (rows, parts) =>
            rows.map((one) =>
              [...one.querySelectorAll(parts)].map((part) =>
                Math.round(part.getBoundingClientRect().left),
              ),
            ),
          `.task-row-title, ${under}`,
        );
      const line = starts[0]?.[0];
      expect(line).toBeGreaterThan(0);
      expect(starts).toEqual(Array.from({ length: count }, (_, n) => starts[n]?.map(() => line)));
    });
  }
}

/** The colours in the strip at the right of the terminal's text, on a ground of pure teal. */
async function coloursInStrip(page: Page): Promise<string[]> {
  const host = await page.locator(".terminal-host").boundingBox();
  if (host === null) return [];
  const { x, y, width, height } = host;
  const clip = { x: x + width - EDGE, y, width: EDGE, height };
  const shot = (await page.screenshot({ clip })).toString("base64");
  return page.evaluate<string[]>(`(async () => {
    const bytes = Uint8Array.from(atob("${shot}"), (c) => c.charCodeAt(0));
    const picture = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const context = new OffscreenCanvas(picture.width, picture.height).getContext("2d");
    context.drawImage(picture, 0, 0);
    const { data } = context.getImageData(0, 0, picture.width, picture.height);
    const seen = new Set();
    for (let at = 0; at < data.length; at += 4) seen.add(data.slice(at, at + 3).join(" "));
    return [...seen];
  })()`);
}

for (const [story, theme, next] of [
  ["terminal--driving", "dark", "light"],
  ["terminal--driving-light", "light", "dark"],
] as const) {
  test(`a ${theme} terminal's scrollbar is as wide as its edge, with no line drawn in it, nor once it turns ${next}`, async ({
    page,
  }) => {
    // A line of nearly any colour shows on it, a white one in the light terminal too.
    await page.addInitScript(`
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(
        ".terminal-host, .terminal-host :is(.xterm, .xterm-viewport, .xterm-scrollable-element) " +
          "{ background: rgb(0 128 128) !important; }",
      );
      document.adoptedStyleSheets = [sheet];
    `);
    await drawn(page, story, "dark");
    await expect.poll(() => terminalScreen(page)).toMatch(/routes/);
    const bar = await page.locator(".terminal-host .scrollbar.vertical").boundingBox();
    expect(bar?.width).toBe(EDGE);
    const terminal = page.locator(".terminal[data-terminal]");
    await expect.poll(() => coloursInStrip(page)).toEqual(["0 128 128"]);
    await read(page, `globalThis.storyTheme("${next}")`);
    await expect(terminal).toHaveAttribute("data-terminal", next);
    await page.waitForTimeout(200);
    expect(await coloursInStrip(page)).toEqual(["0 128 128"]);
  });
}

/** Where the terminal's grid is, how much its well is taller than it with its padding, and the ground. */
const placed = (page: Page) =>
  page.evaluate<{ x: number; y: number; over: number; hatched: boolean }>(`(() => {
    const host = document.querySelector(".terminal-host");
    const { x, y } = host.querySelector(".xterm-screen").getBoundingClientRect();
    return {
      x,
      y,
      over: host.clientHeight - host.querySelector(".xterm").offsetHeight,
      hatched: getComputedStyle(host).backgroundImage !== "none",
    };
  })()`);

for (const height of [253, 260]) {
  test(`taking over a terminal of the view's own size in a well ${height}px tall moves nothing`, async ({
    page,
  }) => {
    // From the first frame, as the fake daemon keeps the size the view says hello with.
    await page.addInitScript(`
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(".terminal-well { flex: none !important; height: ${height}px; }");
      document.adoptedStyleSheets = [sheet];
    `);
    await drawn(page, "terminal--watching-own-size", "dark");
    const well = page.locator(".terminal-well");
    await expect(well).toHaveAttribute("data-watching", "true");
    await expect.poll(() => terminalScreen(page)).toMatch(/routes/);
    const watched = await placed(page);
    expect(watched.over, "a part of a row left over").toBeGreaterThan(1);
    expect(watched.over, "a part of a row left over").toBeLessThan(17);
    await well.locator(".xterm-screen").click();
    await expect(well).not.toHaveAttribute("data-watching");
    expect(await placed(page)).toEqual(watched);
    expect(watched.hatched).toBe(false);
  });
}

test("a grid of the view's own size is on a hatched ground only while the window is another size", async ({
  page,
}) => {
  await drawn(page, "terminal--watching-own-size", "dark");
  const hatched = async () => (await placed(page)).hatched;
  await expect.poll(() => terminalScreen(page)).toMatch(/routes/);
  expect(await hatched()).toBe(false);
  const window = page.viewportSize() ?? { width: 0, height: 0 };
  await page.setViewportSize({ ...window, width: window.width + 100 });
  await expect.poll(hatched).toBe(true);
  await page.setViewportSize(window);
  await expect.poll(hatched).toBe(false);
});

test("a grid smaller than the view's own sits in the middle, on a hatched ground, until taken over", async ({
  page,
}) => {
  await drawn(page, "terminal--driven-elsewhere", "dark");
  const middle = () =>
    page.evaluate<number[]>(`(() => {
      const centre = (selector) => {
        const box = document.querySelector(selector).getBoundingClientRect();
        return [box.x + box.width / 2, box.y + box.height / 2];
      };
      const well = centre(".terminal-host");
      return centre(".terminal-host > .xterm").map((at, axis) => Math.abs(at - well[axis]));
    })()`);
  await expect.poll(async () => Math.max(...(await middle()))).toBeLessThan(1);
  expect((await placed(page)).hatched).toBe(true);
  await page.locator(".terminal-host .xterm-helper-textarea").focus();
  await page.keyboard.press("q");
  await expect.poll(async () => (await placed(page)).hatched).toBe(false);
});

for (const { id, kind, scrolled } of [
  { id: "terminal--shell-full-screen", kind: "a shell", scrolled: /^<engage>q↓+w$/ },
  { id: "terminal--agent-full-screen", kind: "an agent", scrolled: /^<engage>qw$/ },
]) {
  test(`the wheel over ${kind}'s full-screen program driven elsewhere doesn't take it over`, async ({
    page,
  }) => {
    await drawn(page, id, "dark");
    const screen = page.locator(".xterm-screen");
    await screen.hover();
    await page.mouse.wheel(0, 200);
    await screen.click();
    await page.keyboard.press("q");
    await expect.poll(() => sentInStory(page)).toBe("<engage>q");
    // Driving now, a shell's program gets arrow keys, and an agent's, which would recall its
    // prompts for them, still nothing.
    await page.mouse.wheel(0, 200);
    await page.keyboard.press("w");
    await expect.poll(() => sentInStory(page)).toMatch(scrolled);
  });
}

test("a terminal that lost its socket keeps its screen and drops what is typed", async ({
  page,
}) => {
  await drawn(page, "terminal--reconnecting", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  await expect(terminal.getByText("Reconnecting…").first()).toBeVisible();
  await terminal.locator(".xterm-screen").click();
  await page.keyboard.press("q");
  await expect.poll(() => terminalScreen(page)).toMatch(/routes[\s\S]*\$\s*$/);
});

/** How far the terminal's grid starts below its host's top, and ends below its bottom, in pixels. */
const gridInHost = (page: Page) =>
  read(
    page,
    `(() => {
      const box = (selector) => document.querySelector(selector).getBoundingClientRect();
      const [host, grid] = [box(".terminal-host"), box(".terminal-host > .xterm")];
      return { top: Math.round(grid.top - host.top), cut: Math.round(grid.bottom - host.bottom) };
    })()`,
  );

test("a terminal that lost its socket stays put, and shows its bottom rows once its room shrinks", async ({
  page,
}) => {
  await drawn(page, "terminal--reconnecting", "dark");
  await expect(page.getByText("Reconnecting…").first()).toBeVisible();
  expect(await gridInHost(page)).toMatchObject({ top: 0 });
  await page
    .getByRole("region", { name: "api shell" })
    .evaluate((el) => el.parentElement?.setAttribute("style", "display: flex; height: 12rem"));
  await expect.poll(() => gridInHost(page)).toMatchObject({ cut: 0 });
});

const terminalTop = async (page: Page) =>
  Number(await read(page, "globalThis.bazhenViews?.term_story?.top()"));
const gliding = (page: Page) => read(page, "globalThis.bazhenViews.term_story.gliding()");
test("a terminal scrolled back holds its place, counts what comes in, and goes back to live", async ({
  page,
}) => {
  await drawn(page, "terminal--long-history", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  await expect(terminal.getByText("Following new output")).toBeVisible();
  const live = await terminalTop(page);
  await terminal.locator(".xterm-screen").hover();
  await page.mouse.wheel(0, -200);
  await expect(terminal.getByRole("button", { name: "Back to live ↓" })).toBeVisible();
  const held = await terminalTop(page);
  expect(held).toBeLessThan(live);
  const bar = await terminal.locator(".scrollbar.vertical").boundingBox();
  const grid = await terminal.locator(".xterm-screen").boundingBox();
  expect(bar?.x).toBeGreaterThanOrEqual((grid?.x ?? NaN) + (grid?.width ?? NaN));
  await read(page, "globalThis.storyPrints('\\r\\nmore'.repeat(3))");
  const back = terminal.getByRole("button", { name: "3 new lines · Live ↓" });
  await expect(back).toBeVisible();
  await expect(terminal.getByText("Position held · new output below")).toBeVisible();
  expect(await terminalTop(page)).toBe(held);
  await back.press("Enter");
  await expect(back).toHaveCount(0);
  expect(await terminalTop(page)).toBe(live + 3);
  await expect(terminal.locator(".xterm-helper-textarea")).toBeFocused();
  expect(await sentInStory(page)).toBe("");
});

test("no empty scrollbar stands beside a terminal where scrollbars always show", async ({
  playwright,
  baseURL,
}) => {
  // The suite's browser hides every scrollbar, so this one is started without that.
  const browser = await playwright.chromium.launch({ ignoreDefaultArgs: ["--hide-scrollbars"] });
  try {
    const page = await browser.newPage(baseURL === undefined ? {} : { baseURL });
    await drawn(page, "terminal--driving", "dark");
    const taken = await page.evaluate<{ plain: number; viewport: number }>(`(() => {
      const room = (el) => el.offsetWidth - el.clientWidth;
      const plain = document.body.appendChild(document.createElement("div"));
      plain.style.overflowY = "scroll";
      return { plain: room(plain), viewport: room(document.querySelector(".xterm-viewport")) };
    })()`);
    expect(taken.plain, "this browser shows scrollbars").toBeGreaterThan(0);
    expect(taken.viewport).toBe(0);
  } finally {
    await browser.close();
  }
});

/** A story on a touch screen, with the pointer a phone has. */
async function touchStory(
  browser: Browser,
  reducedMotion: "reduce" | "no-preference",
  id = "terminal--long-history",
) {
  const context = await browser.newContext({
    hasTouch: true,
    isMobile: true,
    viewport: { width: 390, height: 844 },
    reducedMotion,
  });
  const page = await context.newPage();
  await drawn(page, id, "dark");
  return { context, page, cdp: await context.newCDPSession(page) };
}

/**
 * A quick swipe of ten steps, 150 px down the terminal unless told otherwise: its events are 10 ms
 * apart, however late sent.
 */
async function flick(
  page: Page,
  cdp: CDPSession,
  { from = 20, step: by = 15 } = {},
): Promise<void> {
  const box = await page.locator(".terminal-host").boundingBox();
  const { x, y } = { x: (box?.x ?? 0) + 60, y: (box?.y ?? 0) + from };
  const start = Date.now() / 1000;
  const send = (type: "touchStart" | "touchMove" | "touchEnd", step: number) =>
    cdp.send("Input.dispatchTouchEvent", {
      type,
      touchPoints: type === "touchEnd" ? [] : [{ x, y: y + step * by }],
      timestamp: start + step * 0.01,
    });
  await send("touchStart", 0);
  for (let step = 1; step <= 10; step++) await send("touchMove", step);
  await send("touchEnd", 11);
}

test("a flick on a touch screen glides on after the finger lifts, and a key stops it", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "no-preference");
  await page.locator(".xterm-helper-textarea").focus();
  await flick(page, cdp);
  await expect.poll(() => gliding(page)).toBe(true);
  // Shift alone types nothing, so the view stays where the glide stopped.
  await page.keyboard.press("Shift");
  expect(await gliding(page)).toBe(false);
  expect(await sentInStory(page)).toBe("");
  await context.close();
});

test("a flick stops where the finger lifts when the system asks for less motion", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce");
  const live = await terminalTop(page);
  await flick(page, cdp);
  expect(await gliding(page)).toBe(false);
  await expect.poll(() => terminalTop(page)).toBeLessThan(live);
  await context.close();
});

/** Puts the story's program on the alternate screen, with the mouse. */
const takesTheMouse = (page: Page) =>
  read(
    page,
    "globalThis.storyPrints('\\x1b[?1049h\\x1b[?1000h\\x1b[?1002h\\x1b[?1006h\\x1b[Htwo words')",
  );

test("a swipe sends a full-screen program with the mouse a wheel report for each row the finger moves", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce", "terminal--driving");
  // In the page but not drawn, as a phone has no status row.
  const following = page.getByText("Following new output");
  await expect(following).toHaveCount(1);
  await takesTheMouse(page);
  // The program may have scrolled back, which the page can't tell.
  await expect(following).toHaveCount(0);
  const rows = Number(
    /×(\d+)/.exec((await page.locator(".terminal-size").textContent()) ?? "")?.[1],
  );
  const screen = await page.locator(".xterm-screen").boundingBox();
  const moved = Math.floor(150 / ((screen?.height ?? 0) / rows));
  await flick(page, cdp);
  const reports = async () => String(await sentInStory(page)).split("\u001b[<64;").length - 1;
  await expect.poll(reports).toBeGreaterThanOrEqual(moved - 1);
  expect(await reports()).toBeLessThanOrEqual(moved + 1);
  await context.close();
});

/** Where a row of the story's grid is on the page, its first row 1, as a program counts them. */
async function rowAt(page: Page, row: number): Promise<{ x: number; y: number }> {
  const screen = await page.locator(".xterm-screen").boundingBox();
  const grid = String(await read(page, "globalThis.bazhenViews.term_story.grid()"));
  if (screen === null) throw new Error("no terminal on the page");
  const height = screen.height / Number(grid.split("x")[1]);
  // Clear of the cursor's own cell, where the input lies on every device.
  return { x: screen.x + 150, y: screen.y + (row - 0.5) * height };
}

/** The element a finger `down` px under a row's middle would touch: `TEXTAREA` where it can paste. */
async function touchedOn(page: Page, row: number, down = 0): Promise<string> {
  const { x, y } = await rowAt(page, row);
  return page.evaluate<string>(`document.elementFromPoint(${x}, ${y + down})?.tagName ?? ""`);
}

/** The row the cursor is on, its first row 1. */
const cursorRow = async (page: Page) =>
  Number(await read(page, "globalThis.bazhenViews.term_story.cursor()[1]")) + 1;

/** Has a full-screen program ask for the mouse's every move, its cursor on `row`. */
async function asksForEveryMove(page: Page, row: number): Promise<void> {
  await takesTheMouse(page);
  await read(page, `globalThis.storyPrints('\\x1b[?1003h\\x1b[${row};3H')`);
  await expect.poll(() => cursorRow(page)).toBe(row);
}

/** The rows of the mouse reports a story's view sent the program, each press and release alone. */
const clickedRows = async (page: Page) =>
  [...String(await sentInStory(page)).matchAll(/\[<0;\d+;(\d+)[Mm]/g)].map((m) => Number(m[1]));

/** The rows of every mouse report a story's view sent the program, each once. */
const reportedRows = async (page: Page) => [
  ...new Set(
    [...String(await sentInStory(page)).matchAll(/\[<\d+;\d+;(\d+)[Mm]/g)].map((m) => Number(m[1])),
  ),
];

test("the input lies over the cursor's line on a touch screen, and out of sight with a mouse", async ({
  browser,
  page: withMouse,
}) => {
  const { context, page } = await touchStory(browser, "reduce", "terminal--driving");
  await drawn(withMouse, "terminal--driving", "dark");
  const input = withMouse.locator(".xterm-helper-textarea");
  expect(await touchedOn(page, await cursorRow(page))).toBe("TEXTAREA");
  expect(await touchedOn(withMouse, await cursorRow(withMouse))).not.toBe("TEXTAREA");
  expect([await computed(input, "opacity"), await computed(input, "z-index")]).toEqual(["0", "-5"]);
  await context.close();
});

test("a tap on the cursor's line, or on the row above or below it, clicks the row it was on", async ({
  browser,
}) => {
  const { context, page } = await touchStory(browser, "reduce", "terminal--driving");
  await asksForEveryMove(page, 10);
  const touched: string[] = [];
  for (const row of [9, 10, 11]) {
    touched.push(await touchedOn(page, row));
    const { x, y } = await rowAt(page, row);
    await page.touchscreen.tap(x, y);
    await expect.poll(async () => (await clickedRows(page)).slice(-2)).toEqual([row, row]);
  }
  expect(await clickedRows(page)).toEqual([9, 9, 10, 10, 11, 11]);
  expect(touched).toEqual(["TEXTAREA", "TEXTAREA", "TEXTAREA"]);
  await context.close();
});

/** Taps row 3, and expects its click to be all the story's program ever heard of the mouse. */
async function hearsOnlyATapOnRow3(page: Page): Promise<void> {
  const { x, y } = await rowAt(page, 3);
  await page.touchscreen.tap(x, y);
  await expect.poll(() => clickedRows(page)).toEqual([3, 3]);
  expect(await reportedRows(page)).toEqual([3]);
}

/** Holds a finger on a row until the browser opens its menu, and gives what it was opened on. */
async function longPress(page: Page, cdp: CDPSession, row: number): Promise<unknown> {
  await read(
    page,
    "(() => { globalThis.menus = []; addEventListener('contextmenu', (event) => menus.push(event), true); })()",
  );
  await cdp.send("Emulation.setEmitTouchEventsForMouse", {
    enabled: true,
    configuration: "mobile",
  });
  const at = { ...(await rowAt(page, row)), button: "left", clickCount: 1 } as const;
  // Chrome doesn't answer a press that opened its menu.
  cdp.send("Input.dispatchMouseEvent", { type: "mousePressed", ...at }).catch(() => undefined);
  await expect.poll(() => read(page, "menus.length")).toBe(1);
  return read(page, "`${menus[0].target.tagName} ${menus[0].defaultPrevented}`");
}

test("a long press on the cursor's line opens the browser's menu on the input, and sends the program nothing of the mouse", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce", "terminal--driving");
  await asksForEveryMove(page, 10);
  expect(await longPress(page, cdp, 10)).toBe("TEXTAREA false");
  // Chrome sends the mouse there just before the menu, and nothing as the finger lifts.
  expect(await reportedRows(page)).toEqual([]);
  await context.close();
});

test("a long press elsewhere in the terminal leaves the next one on the cursor's line to paste", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce", "terminal--driving");
  await asksForEveryMove(page, 10);
  expect(await longPress(page, cdp, 3)).not.toContain("TEXTAREA");
  const sheet = page.getByRole("dialog", { name: "Terminal text" });
  await expect(sheet).toBeVisible();
  // By a key, as Chrome still waits for the finger to lift.
  await page.keyboard.press("Escape");
  await expect(sheet).toHaveCount(0);
  await expect.poll(() => touchedOn(page, 3)).not.toBe("TEXTAREA");
  expect(await touchedOn(page, 10)).toBe("TEXTAREA");
  await context.close();
});

/** Rests a finger on column `col` of a row until the terminal's text opens, then lifts it. */
async function holdForText(page: Page, cdp: CDPSession, row: number, col: number) {
  const { y } = await rowAt(page, row);
  const box = await page.locator(".xterm-screen").boundingBox();
  const cols = Number(
    String(await read(page, "globalThis.bazhenViews.term_story.grid()")).split("x")[0],
  );
  const x = (box?.x ?? 0) + ((col - 0.5) * (box?.width ?? 0)) / cols;
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
  const sheet = page.getByRole("dialog", { name: "Terminal text" });
  await expect(sheet).toBeVisible();
  await cdp.send("Input.dispatchTouchEvent", {
    type: "touchMove",
    touchPoints: [{ x, y: y + 60 }],
  });
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await expect(sheet.locator(".terminal-text-foot")).toBeInViewport({ ratio: 1 });
  return sheet;
}

const selected = (page: Page) => read(page, "getSelection().toString()");

test("a long press on a phone's terminal opens its text at that line with the word selected, and neither scrolls nor focuses the terminal", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce");
  await flick(page, cdp);
  const held = await terminalTop(page);
  const sheet = await holdForText(page, cdp, 3, 7);
  expect(await selected(page)).toBe(`${held + 3}`);
  // React Aria focuses the dialog, and again half a second later.
  await expect(sheet).toBeFocused();
  await page.waitForTimeout(700);
  expect(await selected(page)).toBe(`${held + 3}`);
  const off = await page.evaluate<number>(`(() => {
    const word = getSelection().getRangeAt(0).getBoundingClientRect();
    const body = document.querySelector(".sheet-body").getBoundingClientRect();
    return Math.abs((word.top + word.bottom) / 2 - (body.top + body.bottom) / 2);
  })()`);
  expect(off, "px from the middle of the sheet").toBeLessThan(2);
  await sheet.getByRole("button", { name: "Close" }).tap();
  await expect(sheet).toHaveCount(0);
  expect(await terminalTop(page)).toBe(held);
  await expect(barKey(page, "Copy text")).toBeFocused();
  expect(await sentInStory(page)).toBe("");
  await context.close();
});

test("the button under a phone's terminal text copies what is selected, keeps it selected, and copies all once nothing is", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce");
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const sheet = await holdForText(page, cdp, 3, 7);
  const word = await selected(page);
  const foot = sheet.locator(".terminal-text-foot").getByRole("button");
  await expect(foot).toHaveText("Copy selected");
  await foot.tap();
  await expect(foot).toHaveText("Copied");
  expect(await read(page, "navigator.clipboard.readText()")).toBe(word);
  expect(await selected(page)).toBe(word);
  await page.waitForTimeout(800);
  await read(page, "getSelection().removeAllRanges()");
  await expect(foot).toHaveText("Copy all");
  await context.close();
});

test("a long press on a program with the mouse opens its screen's text, and sends the program nothing of the mouse", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce", "terminal--driving");
  await asksForEveryMove(page, 10);
  const sheet = await holdForText(page, cdp, 1, 6);
  expect(await selected(page)).toBe("words");
  await sheet.getByRole("button", { name: "Close" }).tap();
  await expect(sheet).toHaveCount(0);
  await hearsOnlyATapOnRow3(page);
  await context.close();
});

test("Copy text is the last of a phone's keys while the soft keyboard is up, and gives the terminal its focus back", async ({
  browser,
}) => {
  const { context, page } = await touchStory(browser, "reduce");
  await page.locator(".xterm-helper-textarea").focus();
  await read(page, "document.documentElement.toggleAttribute('data-keyboard', true)");
  await expect(page.locator(".key-bar-keys").getByRole("button").last()).toHaveAccessibleName(
    "Copy text",
  );
  await barKey(page, "Copy text").tap();
  const sheet = page.getByRole("dialog", { name: "Terminal text" });
  await expect(sheet.locator(".terminal-text-foot")).toBeInViewport({ ratio: 1 });
  await sheet.getByRole("button", { name: "Close" }).tap();
  await expect(sheet).toHaveCount(0);
  await expect(page.locator(".xterm-helper-textarea")).toBeFocused();
  await context.close();
});

test("a finger on the cursor's line is left to the phone until it has moved as far as a swipe", async ({
  browser,
}) => {
  const { context, page } = await touchStory(browser, "reduce");
  const { x, y } = await rowAt(page, await cursorRow(page));
  const prevented = await page.evaluate<boolean[]>(`(() => {
    const target = document.elementFromPoint(${x}, ${y});
    const send = (type, clientY) => {
      const touches = [new Touch({ identifier: 1, target, clientX: ${x}, clientY })];
      const event = new TouchEvent(type, { touches, bubbles: true, cancelable: true });
      target.dispatchEvent(event);
      return event.defaultPrevented;
    };
    send("touchstart", ${y});
    return [3, -9, 9, 12, 5].map((moved) => send("touchmove", ${y} + moved));
  })()`);
  expect(prevented).toEqual([false, false, false, true, true]);
  await context.close();
});

test("a finger lifted late from the cursor's line, with no menu, sends the program nothing of the mouse", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce", "terminal--driving");
  await asksForEveryMove(page, 10);
  const at = await rowAt(page, 10);
  const start = Date.now() / 1000;
  await cdp.send("Input.dispatchTouchEvent", {
    type: "touchStart",
    touchPoints: [at],
    timestamp: start,
  });
  await cdp.send("Input.dispatchTouchEvent", {
    type: "touchEnd",
    touchPoints: [],
    timestamp: start + 0.9,
  });
  await hearsOnlyATapOnRow3(page);
  await context.close();
});

test("text pasted where a long press is offered reaches the program once, as a paste, and typing goes on", async ({
  browser,
}) => {
  const { context, page } = await touchStory(browser, "reduce", "terminal--driving");
  await read(page, "globalThis.storyPrints('\\x1b[?2004h')");
  const row = await cursorRow(page);
  const { x, y } = await rowAt(page, row);
  await page.touchscreen.tap(x, y);
  await expect(page.locator(".xterm-helper-textarea")).toBeFocused();
  const pasted = await page.evaluate<string>(`(() => {
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", "two words");
    const touched = document.elementFromPoint(${x}, ${y});
    touched.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
    return touched.tagName;
  })()`);
  await page.keyboard.type("ls");
  await expect.poll(() => sentInStory(page)).toBe("\u001b[200~two words\u001b[201~ls");
  expect(pasted).toBe("TEXTAREA");
  await context.close();
});

test("a cursor on the last row gives a phone's terminal nothing to scroll to", async ({
  browser,
}) => {
  const { context, page } = await touchStory(browser, "reduce", "terminal--driving");
  // No room left under the grid, which would hide a scroll of a few pixels.
  await read(
    page,
    `(() => {
      const host = document.querySelector(".terminal-host");
      const grid = document.querySelector(".xterm").getBoundingClientRect();
      host.style.flex = "none";
      host.style.height = Math.ceil(grid.height) + "px";
    })()`,
  );
  await read(page, "globalThis.storyPrints('\\x1b[999;1H')");
  const rows = Number(
    String(await read(page, "globalThis.bazhenViews.term_story.grid()")).split("x")[1],
  );
  await expect.poll(() => cursorRow(page)).toBe(rows);
  const { x, y } = await rowAt(page, rows);
  const touched = await touchedOn(page, rows);
  await page.touchscreen.tap(x, y);
  await expect(page.locator(".xterm-helper-textarea")).toBeFocused();
  const host = await page.evaluate<{ over: number; top: number }>(`(() => {
    const { scrollHeight, clientHeight, scrollTop } = document.querySelector(".terminal-host");
    return { over: scrollHeight - clientHeight, top: scrollTop };
  })()`);
  expect({ touched, ...host }).toEqual({ touched: "TEXTAREA", over: 0, top: 0 });
  await context.close();
});

test("a swipe that starts on the cursor's line scrolls back, where no long press is offered until the newest output", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce");
  const live = await terminalTop(page);
  const row = await cursorRow(page);
  const host = await page.locator(".terminal-host").boundingBox();
  const { y } = await rowAt(page, row);
  expect(await touchedOn(page, row)).toBe("TEXTAREA");
  await flick(page, cdp, { from: y - (host?.y ?? 0), step: 8 });
  await expect.poll(() => terminalTop(page)).toBeLessThan(live);
  await expect.poll(() => touchedOn(page, row)).not.toBe("TEXTAREA");
  await page.locator(".terminal-live").getByRole("button").tap();
  await expect.poll(() => touchedOn(page, row)).toBe("TEXTAREA");
  await context.close();
});

/** Takes over the page's animation frames, which then run only in `framesOf`. */
const holdFrames = (page: Page) =>
  read(
    page,
    "(() => { globalThis.heldFrames = []; globalThis.requestAnimationFrame = (run) => heldFrames.push(run); })()",
  );
/** Runs `count` frames 16 ms apart: the wheel reports each sent, and how far down it was panned. */
const framesOf = (page: Page, count: number) =>
  page.evaluate<{ reports: number; top: number }[]>(`Array.from({ length: ${count} }, (_, n) => {
    const reports = () => storySent.join("").split("\\u001b[<6").length - 1;
    const before = reports();
    for (const run of heldFrames.splice(0)) run(1_000 + n * 16);
    return { reports: reports() - before, top: document.querySelector(".terminal-host").scrollTop };
  })`);

test("a glide sends a full-screen program with the mouse at most four wheel reports at once, 60 ms apart", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "no-preference", "terminal--driving");
  await takesTheMouse(page);
  await holdFrames(page);
  await flick(page, cdp);
  await expect.poll(() => gliding(page)).toBe(true);
  // The first frame starts the glide's clock. 60 ms is over in the fourth after it, and so on.
  const reports = (await framesOf(page, 13)).map((frame) => frame.reports);
  expect(reports.flatMap((sent, frame) => (sent > 0 ? [frame] : []))).toEqual([4, 8, 12]);
  expect(Math.max(...reports)).toBe(4);
  await context.close();
});

test("a glide pans a grid larger than the view in every frame, though its program has the mouse", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(
    browser,
    "no-preference",
    "terminal--watching-larger",
  );
  await takesTheMouse(page);
  await expect.poll(() => pannedTo(page)).toMatchObject({ top: 0 });
  await holdFrames(page);
  await flick(page, cdp, { from: 120, step: -4 });
  await expect.poll(() => gliding(page)).toBe(true);
  const tops = (await framesOf(page, 5)).map((frame) => frame.top);
  expect(tops).toEqual([...new Set(tops)].toSorted((a, b) => a - b));
  await context.close();
});

/** The driving story on `platform`, a Mac unless told otherwise, and its mouse over the cells. */
async function mouseStory(page: Page, platform = "MacIntel") {
  await page.addInitScript(
    `Object.defineProperty(navigator, 'platform', { get: () => '${platform}' })`,
  );
  await drawn(page, "terminal--driving", "dark");
  const at = async (col: number, row: number) => {
    const screen = await page.locator(".xterm-screen").boundingBox();
    const size = /(\d+)×(\d+)/.exec(await page.locator(".terminal-size").innerText());
    if (screen === null || size === null) throw new Error("no terminal on the page");
    return [
      screen.x + (col * screen.width) / Number(size[1]) + 1,
      screen.y + ((row + 0.5) * screen.height) / Number(size[2]),
    ] as const;
  };
  return {
    /** Moves to the start of a cell, with no button held unless one already is. */
    move: async (...cell: readonly [number, number]) => page.mouse.move(...(await at(...cell))),
    /** Presses at the start of one cell and lets go at the start of another, or of the same. */
    drag: async (from: readonly [number, number], to = from) => {
      await page.mouse.move(...(await at(...from)));
      await page.mouse.down();
      if (to !== from) await page.mouse.move(...(await at(...to)), { steps: 5 });
      await page.mouse.up();
    },
    copied: () =>
      read(
        page,
        "(() => { const clipboardData = new DataTransfer(); document.querySelector('.terminal .xterm-helper-textarea').dispatchEvent(new ClipboardEvent('copy', { clipboardData, bubbles: true, cancelable: true })); return clipboardData.getData('text/plain'); })()",
      ),
  };
}

test("on a Mac, Option-drag selects a full-screen program's text though it has the mouse, and Option-click sends it no arrows", async ({
  page,
}) => {
  const { drag, copied } = await mouseStory(page);
  await takesTheMouse(page);
  await read(page, "globalThis.storyPrints('\\r\\n\\n\\n\\n')");
  await expect.poll(() => terminalScreen(page)).toMatch(/^two words/);
  await drag([0, 0], [9, 0]);
  await expect.poll(() => sentInStory(page)).toContain("\u001b[<0;");
  expect(await copied()).toBe("");
  const sent = await sentInStory(page);
  await page.keyboard.down("Alt");
  await drag([0, 0], [9, 0]);
  expect(await copied()).toBe("two words");
  await drag([3, 0]);
  await page.keyboard.up("Alt");
  expect(await sentInStory(page)).toBe(sent);
});

test("on a tablet with a mouse, a click and a drag on the cursor's line are the program's, and Option-drag selects there", async ({
  browser,
}) => {
  const context = await browser.newContext({
    hasTouch: true,
    viewport: { width: 1180, height: 820 },
    userAgent:
      "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
  });
  const page = await context.newPage();
  await page.addInitScript("Object.defineProperty(navigator, 'maxTouchPoints', { get: () => 5 })");
  const { drag, copied } = await mouseStory(page);
  await takesTheMouse(page);
  await expect.poll(() => terminalScreen(page)).toMatch(/^two words/);
  // To the foot of the line, though the main pointer is the mouse.
  expect([await cursorRow(page), await touchedOn(page, 1), await touchedOn(page, 1, 7)]).toEqual([
    1,
    "TEXTAREA",
    "TEXTAREA",
  ]);
  await drag([3, 0]);
  await expect.poll(() => sentInStory(page)).toBe("\u001b[<0;4;1M\u001b[<0;4;1m");
  await drag([0, 0], [9, 0]);
  await expect.poll(() => sentInStory(page)).toMatch(/\[<32;\d+;1M.*\[<0;10;1m$/);
  const sent = await sentInStory(page);
  await page.keyboard.down("Alt");
  await drag([0, 0], [9, 0]);
  await page.keyboard.up("Alt");
  expect(await copied()).toBe("two words");
  expect(await sentInStory(page)).toBe(sent);
  await context.close();
});

for (const { on, platform, key } of [
  { on: "a Mac, Option-drag", platform: "MacIntel", key: "Alt" },
  { on: "Linux, Shift-drag", platform: "Linux x86_64", key: "Shift" },
]) {
  test(`on ${on}'s selection stays as the mouse moves over a program that asks for every move, until a click`, async ({
    page,
  }) => {
    const { drag, move, copied } = await mouseStory(page, platform);
    await takesTheMouse(page);
    await read(page, "globalThis.storyPrints('\\x1b[?1003h\\r\\n\\n\\n\\n')");
    await expect.poll(() => terminalScreen(page)).toMatch(/^two words/);
    const moves = async () => String(await sentInStory(page)).split("\u001b[<35;").length - 1;
    await move(12, 3);
    await expect.poll(moves).toBeGreaterThan(0);
    await page.keyboard.down(key);
    await drag([0, 0], [9, 0]);
    await page.keyboard.up(key);
    expect(await copied()).toBe("two words");
    const passed = await moves();
    await move(14, 3);
    await move(16, 2);
    expect(await copied()).toBe("two words");
    expect(await moves()).toBe(passed);
    await drag([3, 2]);
    expect(await copied()).toBe("");
    await move(18, 3);
    await expect.poll(moves).toBeGreaterThan(passed);
  });
}

test("on a Mac, Option-drag selects a block at a shell's prompt, and Option-click moves its cursor", async ({
  page,
}) => {
  const { drag, copied } = await mouseStory(page);
  // A program that had the mouse and gave it back.
  await takesTheMouse(page);
  await read(
    page,
    "globalThis.storyPrints('\\x1b[?1002l\\x1b[?1000l\\x1b[?1049l\\x1b[2J\\x1b[Habcdef\\r\\nghijkl')",
  );
  await expect.poll(() => terminalScreen(page)).toMatch(/^abcdef\nghijkl/);
  await page.keyboard.down("Alt");
  await drag([0, 0], [2, 1]);
  expect(await copied()).toBe("ab\ngh");
  expect(await sentInStory(page)).toBe("");
  await drag([3, 1]);
  await page.keyboard.up("Alt");
  expect(await sentInStory(page)).toBe("\u001b[D".repeat(3));
});

test("a terminal whose theme changes keeps its place, its stream and the lease", async ({
  page,
}) => {
  await drawn(page, "terminal--scrolled-back", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  const ground = terminal.locator(".xterm-scrollable-element");
  const dark = await computed(ground, "background-color");
  await read(page, "globalThis.storyTheme('light')");
  await expect(terminal).toHaveAttribute("data-terminal", "light");
  await expect.poll(() => computed(ground, "background-color")).not.toBe(dark);
  await expect(terminal.getByText("Position held")).toBeVisible();
  expect(await streams(page)).toEqual({ opened: 1, closed: 0 });
  await terminal.locator(".xterm-helper-textarea").focus();
  await page.keyboard.press("q");
  await expect.poll(() => terminalScreen(page)).toMatch(/line 200q\s*$/);
  expect(await sentInStory(page)).toBe("q");
});

const streams = (page: Page) => read(page, "globalThis.storyStreams");
/** Shows another terminal in the story's place, once its stream has drawn it. */
const showInStory = async (page: Page, terminalId: string) => {
  await read(page, `globalThis.storyShows("${terminalId}")`);
  await expect
    .poll(() => read(page, `globalThis.bazhenViews?.${terminalId}?.screen() ?? ""`))
    .not.toMatch(/^\s*$/);
};

test("a terminal shown again soon is as it was left, on the stream it had", async ({ page }) => {
  await drawn(page, "terminal--scrolled-back", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  const place = await terminalTop(page);
  await showInStory(page, "term_other");
  await expect(terminal.getByText("Following new output")).toBeVisible();
  await expect(terminal.locator(".terminal-host")).toHaveCount(1);
  await read(page, "globalThis.storyPrints('\\r\\nmore'.repeat(3))");
  await showInStory(page, "term_story");
  await expect(terminal.getByText("Position held")).toBeVisible();
  await expect(terminal.getByRole("button", { name: /3 new lines/ })).toBeVisible();
  expect(await terminalTop(page)).toBe(place);
  await terminal.locator(".xterm-helper-textarea").focus();
  await page.keyboard.press("q");
  await expect.poll(() => terminalScreen(page)).toMatch(/moreq\s*$/);
  // Hidden, it gave up the lease. Its program asked for no focus reports, so it gets none.
  expect(await sentInStory(page)).toBe("<engage>q");
  expect(await streams(page)).toEqual({ opened: 2, closed: 0 });
});

test("a program is told its terminal lost focus as it is hidden, and has it again before the next key", async ({
  page,
}) => {
  await drawn(page, "terminal--driven-elsewhere", "dark");
  const input = page.locator(".terminal .xterm-helper-textarea");
  await input.focus();
  await page.keyboard.press("q");
  // Hidden with focus in it, as a key that opens another terminal does.
  await showInStory(page, "term_other");
  await expect.poll(() => sentInStory(page)).toBe("<engage>\u001b[Iq\u001b[O");
  await showInStory(page, "term_story");
  await input.focus();
  await page.keyboard.press("w");
  await expect.poll(() => sentInStory(page)).toBe("<engage>\u001b[Iq\u001b[O<engage>\u001b[Iw");
});

test("a terminal hidden and shown again in one turn goes on driving", async ({ page }) => {
  await drawn(page, "terminal--driving", "dark");
  await read(page, "globalThis.storyGuards()");
  const input = page.locator(".terminal .xterm-helper-textarea");
  await input.focus();
  await page.keyboard.press("q");
  await expect.poll(() => terminalScreen(page)).toMatch(/q\s*$/);
  expect(await sentInStory(page)).toBe("q");
});

test("a terminal hidden before three others is let go, and opened anew once shown", async ({
  page,
}) => {
  await drawn(page, "terminal--driving", "dark");
  for (const other of ["term_a", "term_b", "term_c"]) await showInStory(page, other);
  expect(await streams(page)).toEqual({ opened: 4, closed: 0 });
  await showInStory(page, "term_d");
  expect(await streams(page)).toEqual({ opened: 5, closed: 1 });
  await showInStory(page, "term_story");
  // Hiding the one it replaced let the next oldest go.
  expect(await streams(page)).toEqual({ opened: 6, closed: 2 });
});

test("a terminal that ended isn't kept once hidden", async ({ page }) => {
  await drawn(page, "terminal--ended", "dark");
  await showInStory(page, "term_other");
  await showInStory(page, "term_story");
  expect(await read(page, "globalThis.storyStreams.opened")).toBe(3);
});

test("a terminal whose program is started again closes the view of the one before", async ({
  page,
}) => {
  await drawn(page, "terminal--driving", "dark");
  await read(page, "globalThis.storyRestarts()");
  await expect.poll(() => streams(page)).toEqual({ opened: 2, closed: 1 });
  await expect.poll(() => terminalScreen(page)).toMatch(/routes/);
});

test("a hidden terminal asks for no room", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  // Drawn in a smaller font, so its room is reckoned and not measured.
  await drawn(page, "terminal--watching-larger", "dark");
  await expect.poll(() => fontIn(page)).toBe(10);
  await read(page, "globalThis.storyRooms.length = 0");
  await showInStory(page, "term_other");
  await page.setViewportSize({ width: 360, height: 600 });
  const askedOn = (id: string) =>
    read(page, `globalThis.storyRooms.filter(({ path }) => path.includes("${id}")).length`);
  // Its hello, then the new room once that has held: a hidden one would have asked by then too.
  await expect.poll(() => askedOn("term_other")).toBe(2);
  expect(await askedOn("term_story")).toBe(0);
});

test("only a terminal on the page holds a WebGL context", async ({ page }) => {
  await page.addInitScript({
    content: `
      const contexts = new Set();
      const { getContext } = HTMLCanvasElement.prototype;
      HTMLCanvasElement.prototype.getContext = function (...args) {
        const context = getContext.apply(this, args);
        if (context instanceof WebGL2RenderingContext) contexts.add(context);
        return context;
      };
      globalThis.storyContexts = () => [...contexts].filter((gl) => !gl.isContextLost()).length;
    `,
  });
  const held = () => read(page, "globalThis.storyContexts()");
  await drawn(page, "terminal--driving", "dark");
  await expect.poll(held).toBe(1);
  for (const id of ["term_a", "term_b", "term_story"]) {
    await showInStory(page, id);
    await expect.poll(held).toBe(1);
    await expect(page.locator(".xterm-screen canvas").first()).toBeAttached();
  }
});

test("a terminal shown again asks for the room it has now", async ({ page }) => {
  await drawn(page, "terminal--driving", "dark");
  const wide = await roomAsked(page);
  await showInStory(page, "term_other");
  await page.setViewportSize({ width: 700, height: 600 });
  await expect.poll(() => roomAsked(page)).not.toBe(wide);
  const room = await roomAsked(page);
  await read(page, "globalThis.storyRoom = null");
  await showInStory(page, "term_story");
  await expect.poll(() => roomAsked(page)).toBe(room);
});

const fontIn = (page: Page) => read(page, "globalThis.bazhenViews.term_story.font()");
const roomAsked = (page: Page) => read(page, "globalThis.storyRoom");
/** How far the host is panned over the grid. */
const pannedTo = (page: Page) =>
  read(
    page,
    `(({ scrollLeft, scrollTop }) => ({ left: Math.round(scrollLeft), top: Math.round(scrollTop) }))(
      document.querySelector(".terminal-host"))`,
  );

test("a grid larger than the view shrinks, pans after the cursor until panned by hand, and again when asked", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await drawn(page, "terminal--watching-larger", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  await expect(terminal.getByText("120×30 · scaled, follows the cursor")).toBeAttached();
  expect(await fontIn(page)).toBe(10);
  await read(page, "globalThis.storyPrints('\\x1b[H')");
  await expect.poll(() => pannedTo(page)).toEqual({ left: 0, top: 0 });

  await terminal.locator(".xterm-screen").hover({ position: { x: 100, y: 100 } });
  await page.mouse.wheel(90, 60);
  const follow = terminal.getByRole("button", { name: "Follow the cursor" });
  await expect(follow).toBeVisible();
  const byHand = await pannedTo(page);
  expect(byHand).toEqual({ left: 90, top: 60 });
  await read(page, "globalThis.storyPrints('\\x1b[30;120H')");
  await read(page, "new Promise((done) => setTimeout(done, 100))");
  expect(await pannedTo(page)).toEqual(byHand);

  await follow.click();
  await expect(follow).toHaveCount(0);
  expect(await pannedTo(page)).not.toEqual(byHand);
  expect(await sentInStory(page)).toBe("");
});

test("a terminal larger than the view that nobody drives shrinks and pans to each end of its grid, and isn't taken over", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await drawn(page, "terminal--watching-undriven", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  await expect(terminal.getByText("120×30 · scaled, follows the cursor")).toBeAttached();
  await expect(terminal.getByText("api", { exact: true })).toBeVisible();
  expect(await fontIn(page)).toBe(10);
  /** The edges of the grid that are in view. */
  const edges = () =>
    read(
      page,
      `(() => {
        const box = document.querySelector(".terminal-host").getBoundingClientRect();
        const grid = document.querySelector(".xterm-screen").getBoundingClientRect();
        return {
          top: grid.top >= box.top,
          left: grid.left >= box.left,
          bottom: grid.bottom <= box.bottom,
          right: grid.right <= box.right,
        };
      })()`,
    );
  await read(page, "globalThis.storyPrints('\\x1b[H')");
  await expect.poll(edges).toEqual({ top: true, left: true, bottom: false, right: false });
  await read(page, "globalThis.storyPrints('\\x1b[30;120H')");
  await expect.poll(edges).toEqual({ top: false, left: false, bottom: true, right: true });
  expect(await sentInStory(page)).toBe("");
});

test("a view of a shrunk grid asks for the room it has in its own font, and draws in it once it drives", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await drawn(page, "terminal--watching-larger", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  await expect.poll(() => fontIn(page)).toBe(10);
  const [cols, rows] = String(await roomAsked(page))
    .split("x")
    .map(Number);
  await terminal.evaluate((el) =>
    el.parentElement?.setAttribute("style", "display: flex; height: calc(20rem + 90px)"),
  );
  // At 18px a row.
  await expect.poll(() => roomAsked(page)).toBe(`${cols}x${(rows ?? NaN) + 5}`);
  await terminal.locator(".xterm-helper-textarea").focus();
  await page.keyboard.press("q");
  await expect.poll(() => sentInStory(page)).toBe("<engage>q");
  await expect.poll(() => fontIn(page)).toBe(14);
});

test("a swipe pans a grid larger than the view, before it scrolls its history", async ({
  browser,
}) => {
  const { context, page, cdp } = await touchStory(browser, "reduce", "terminal--watching-larger");
  await expect.poll(() => fontIn(page)).toBe(10);
  const before = Object(await pannedTo(page));
  await flick(page, cdp);
  await expect(page.getByRole("button", { name: "Follow the cursor" })).toBeVisible();
  expect(Object(await pannedTo(page)).top).toBeLessThan(before.top);
  await context.close();
});

test("a view panned sideways while scrolled back stays panned once back at live", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await drawn(page, "terminal--watching-larger", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  await read(page, "globalThis.storyPrints('\\r\\nmore'.repeat(60))");
  await expect.poll(() => terminalTop(page)).toBeGreaterThan(50);
  await terminal.locator(".terminal-host").hover();
  await page.mouse.wheel(0, -900);
  await expect(terminal.getByText("Position held")).toBeAttached();
  const follow = terminal.getByRole("button", { name: "Follow the cursor" });
  await follow.click();
  await expect(follow).toHaveCount(0);
  await terminal.locator(".terminal-host").hover();
  await page.mouse.wheel(120, 20);
  await expect(follow).toBeVisible();
  const { left } = Object(await pannedTo(page));
  await terminal.getByRole("button", { name: "Back to live ↓" }).click();
  await expect(terminal.getByText("Following new output")).toBeAttached();
  expect(Object(await pannedTo(page)).left).toBe(left);
});

test("a phone's words over a terminal know, as the person scrolls, whether the cursor's line is under them", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await drawn(page, "terminal--watching-larger", "dark");
  const terminal = page.getByRole("region", { name: "api shell" });
  const low = terminal.locator(".terminal-status[data-cursor-high]");
  await read(page, "globalThis.storyPrints('\\r\\nmore'.repeat(60) + '\\x1b[2J\\x1b[H')");
  await expect(low).toHaveCount(1);
  await terminal.locator(".terminal-host").hover();
  await page.mouse.wheel(0, -900);
  const back = terminal.getByRole("button", { name: "Back to live ↓" });
  await expect(back).toBeVisible();
  await expect(low).toHaveCount(0);
  await back.click();
  await expect(low).toHaveCount(1);
});

test("a view panned by hand is where it was once shown again", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await drawn(page, "terminal--watching-larger", "dark");
  await page.locator(".terminal-host").hover();
  await page.mouse.wheel(-90, -40);
  const follow = page.getByRole("button", { name: "Follow the cursor" });
  await expect(follow).toBeVisible();
  const at = await pannedTo(page);
  await showInStory(page, "term_other");
  await expect(follow).toHaveCount(0);
  await showInStory(page, "term_story");
  await expect(follow).toBeVisible();
  expect(await pannedTo(page)).toEqual(at);
});

test("the wheel pans a full-screen program another view drives, and is the program's once this one does", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await drawn(page, "terminal--watching-larger", "dark");
  // The alternate screen, with mouse reports.
  await read(page, "globalThis.storyPrints('\\x1b[?1049h\\x1b[?1000h\\x1b[?1006h\\x1b[H')");
  await expect.poll(() => pannedTo(page)).toEqual({ left: 0, top: 0 });
  await page.locator(".terminal-host").hover();
  await page.mouse.wheel(0, 60);
  await expect.poll(() => pannedTo(page)).toEqual({ left: 0, top: 60 });
  await page.locator(".xterm-helper-textarea").focus();
  await page.keyboard.press("q");
  await expect.poll(() => sentInStory(page)).toBe("<engage>q");
  // The story's daemon leaves the grid larger than the room, as a real one does for a moment.
  await page.mouse.wheel(0, 200);
  await expect.poll(() => sentInStory(page)).toMatch(/^<engage>q.*\[<65;/);
});

test("a view of a shrunk grid measures its room again once the page is zoomed", async ({
  browser,
}) => {
  const open = async (width: number, deviceScaleFactor: number) => {
    const context = await browser.newContext({
      viewport: { width, height: 844 },
      deviceScaleFactor,
    });
    const page = await context.newPage();
    await drawn(page, "terminal--watching-larger", "dark");
    await expect.poll(() => fontIn(page)).toBe(10);
    return { context, page };
  };
  const [zoomed, fresh] = [await open(390, 1), await open(380, 1.5)];
  const cdp = await zoomed.context.newCDPSession(zoomed.page);
  await cdp.send("Emulation.setDeviceMetricsOverride", {
    width: 380,
    height: 844,
    deviceScaleFactor: 1.5,
    mobile: false,
  });
  await expect.poll(() => roomAsked(zoomed.page)).toBe(await roomAsked(fresh.page));
  await zoomed.context.close();
  await fresh.context.close();
});

/** What a story's view sent, once cleared, with every control character spelled out. */
const sentBy = async (page: Page, act: () => Promise<void>) => {
  await read(page, "globalThis.storySent.length = 0");
  await act();
  return () => read(page, "JSON.stringify(globalThis.storySent.join(''))");
};

const PHONE = { hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } };
/** What tells the page it runs on a Mac. */
const AS_MAC = 'Object.defineProperty(navigator, "platform", { value: "MacIntel" })';

const barKey = (page: Page, name: string) =>
  page.getByRole("toolbar", { name: "Terminal keys" }).getByRole("button", { name, exact: true });

test("the key bar types what a phone's keyboard lacks, and takes over as a typed key does", async ({
  browser,
}) => {
  const context = await browser.newContext(PHONE);
  const page = await context.newPage();
  await drawn(page, "terminal--driven-elsewhere", "dark");
  const first = await sentBy(page, () => barKey(page, "Esc").tap());
  await expect.poll(first).toBe(JSON.stringify("<engage>\u001b"));
  for (const [name, bytes] of [
    ["Tab", "\t"],
    ["Up arrow", "\u001b[A"],
    ["Newline", "\u001b\r"],
    ["Enter", "\r"],
  ] as const) {
    const sent = await sentBy(page, () => barKey(page, name).tap());
    await expect.poll(sent, name).toBe(JSON.stringify(bytes));
  }
  await read(page, "globalThis.storyPrints('\\x1b[?1h')");
  const application = await sentBy(page, () => barKey(page, "Up arrow").tap());
  await expect.poll(application).toBe(JSON.stringify("\u001bOA"));
  await context.close();
});

/** Opens the text of a story's terminal on a phone, with a clipboard or without one. */
async function textOnPhone(browser: Browser, story: string, { clipboard = true } = {}) {
  const context = await browser.newContext(PHONE);
  if (clipboard) await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  else await context.addInitScript("delete Navigator.prototype.clipboard");
  const page = await context.newPage();
  await drawn(page, story, "dark");
  await page.locator(".xterm-helper-textarea").focus();
  const sent = await sentBy(page, () => barKey(page, "Copy text").tap());
  const sheet = page.getByRole("dialog", { name: "Terminal text" });
  await expect(sheet.locator(".terminal-text-foot")).toBeInViewport({ ratio: 1 });
  return { context, page, sheet, text: sheet.locator("pre"), sent };
}

test("a terminal's text on a phone opens at its end, holds still as output comes in, and is copied whole", async ({
  browser,
}) => {
  const { context, page, sheet, text, sent } = await textOnPhone(browser, "terminal--long-history");
  const lines = Array.from({ length: 200 }, (_, n) => `line ${n + 1}`).join("\n");
  await expect(text).toHaveText(lines, { useInnerText: true });
  const end = await text.evaluate((el) => {
    const range = el.ownerDocument.createRange();
    range.selectNodeContents(el);
    const last = [...range.getClientRects()].at(-1);
    return { x: (last?.x ?? 0) + 3, y: (last?.y ?? 0) + (last?.height ?? 0) / 2 };
  });
  expect(end.y, "where the last line is").toBeLessThan(PHONE.viewport.height);
  await page.mouse.dblclick(end.x, end.y);
  const held = () =>
    read(
      page,
      "[getSelection().toString().trim(), document.querySelector('.sheet-body').scrollTop]",
    );
  const before = await held();
  expect(before).toEqual(["line", expect.any(Number)]);
  await read(page, "globalThis.storyPrints('\\r\\nlater')");
  await expect.poll(() => terminalScreen(page)).toContain("later");
  expect(await held()).toEqual(before);
  await expect(text).toHaveText(lines, { useInnerText: true });
  await read(page, "getSelection().removeAllRanges()");
  await sheet.getByRole("button", { name: "Copy all" }).tap();
  await expect(sheet.getByRole("button", { name: "Copied" })).toBeVisible();
  expect(await read(page, "navigator.clipboard.readText()")).toBe(lines);
  await sheet.getByRole("button", { name: "Close" }).tap();
  await expect(sheet).toHaveCount(0);
  await expect(barKey(page, "Copy text")).toBeInViewport({ ratio: 1 });
  await expect(barKey(page, "Copy text")).toBeFocused();
  expect(await sent()).toBe(JSON.stringify(""));
  await context.close();
});

test("a full-screen program's text is its screen, and says so, with no copy of all where the page has no clipboard", async ({
  browser,
}) => {
  const { context, sheet, text } = await textOnPhone(browser, "terminal--agent-full-screen", {
    clipboard: false,
  });
  await expect(text).toHaveText(`line 1${"\n".repeat(11)}:`, { useInnerText: true });
  await expect(sheet.getByText("Only what is on the screen.")).toBeInViewport({ ratio: 1 });
  await expect(sheet.getByRole("button")).toHaveText(["Close"]);
  await context.close();
});

/** Changes what the story's terminals' keys send, as a Reload of config.toml does. */
const bindInStory = (page: Page, keys: Record<string, string>) =>
  read(page, `globalThis.storyKeys(${JSON.stringify(keys)})`);

test("a terminal's keys send what they are bound to now, in one already open and one hidden meanwhile", async ({
  page,
}) => {
  await drawn(page, "terminal--driving", "dark");
  const typing = page.locator(".xterm-helper-textarea");
  await typing.focus();
  await bindInStory(page, { "ctrl+enter": "one", f6: "six" });
  const open = await sentBy(page, async () => {
    await page.keyboard.press("Control+Enter");
    await page.keyboard.press("F6");
  });
  await expect.poll(open).toBe(JSON.stringify("onesix"));
  await showInStory(page, "term_other");
  await bindInStory(page, { "ctrl+enter": "two" });
  await showInStory(page, "term_story");
  await typing.focus();
  const shownAgain = await sentBy(page, () => page.keyboard.press("Control+Enter"));
  await expect.poll(shownAgain).toMatch(/two"$/);
  expect(await streams(page)).toEqual({ opened: 2, closed: 0 });
});

test("a key held, or text half composed, as the keys change is sent once", async ({ page }) => {
  await drawn(page, "terminal--driving", "dark");
  await page.locator(".xterm-helper-textarea").focus();
  await bindInStory(page, { "ctrl+j": "one" });
  const held = await sentBy(page, async () => {
    await page.keyboard.down("Control");
    await page.keyboard.down("j");
    await bindInStory(page, { "ctrl+j": "two" });
    await page.keyboard.up("j");
    await page.keyboard.up("Control");
    await page.keyboard.press("q");
  });
  await expect.poll(held).toBe(JSON.stringify("oneq"));
  const cdp = await page.context().newCDPSession(page);
  const composed = await sentBy(page, async () => {
    await cdp.send("Input.imeSetComposition", { text: "に", selectionStart: 1, selectionEnd: 1 });
    await bindInStory(page, { "ctrl+j": "three" });
    await cdp.send("Input.insertText", { text: "に" });
    await page.keyboard.press("Control+j");
  });
  await expect.poll(composed).toBe(JSON.stringify("にthree"));
});

test("the key bar sends what its keys are bound to now", async ({ browser }) => {
  const context = await browser.newContext(PHONE);
  const page = await context.newPage();
  await drawn(page, "terminal--driving", "dark");
  await bindInStory(page, { "shift+enter": "bound" });
  const sent = await sentBy(page, () => barKey(page, "Newline").tap());
  await expect.poll(sent).toBe(JSON.stringify("bound"));
  await context.close();
});

test("the key bar's Ctrl opens the keyboard, and is held for one key", async ({ browser }) => {
  const context = await browser.newContext(PHONE);
  const page = await context.newPage();
  await drawn(page, "terminal--driving", "dark");
  const ctrl = barKey(page, "Ctrl");
  await ctrl.tap();
  await expect(ctrl).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".xterm-helper-textarea")).toBeFocused();
  const typed = await sentBy(page, () => page.keyboard.type("cc"));
  await expect.poll(typed).toBe(JSON.stringify("\u0003c"));
  await expect(ctrl).toHaveAttribute("aria-pressed", "false");
  await ctrl.tap();
  const arrow = await sentBy(page, () => barKey(page, "Right arrow").tap());
  await expect.poll(arrow).toBe(JSON.stringify("\u001b[1;5C"));
  await expect(ctrl).toHaveAttribute("aria-pressed", "false");
  await expect(page.locator(".xterm-helper-textarea")).toBeFocused();
  await context.close();
});

test("the key bar's Ctrl is let go once focus leaves the terminal", async ({ browser }) => {
  const context = await browser.newContext(PHONE);
  const page = await context.newPage();
  await drawn(page, "terminal--driving", "dark");
  const ctrl = barKey(page, "Ctrl");
  await ctrl.tap();
  await expect(ctrl).toHaveAttribute("aria-pressed", "true");
  await page.locator(".xterm-helper-textarea").blur();
  await expect(ctrl).toHaveAttribute("aria-pressed", "false");
  await context.close();
});

test("a phone shows the key bar's Enter and Close keyboard whole, without scrolling", async ({
  browser,
}) => {
  const context = await browser.newContext(PHONE);
  const page = await context.newPage();
  await drawn(page, "terminal--driving", "dark");
  await read(page, "document.documentElement.toggleAttribute('data-keyboard', true)");
  await expect(barKey(page, "Enter")).toBeInViewport({ ratio: 1 });
  await expect(barKey(page, "Close keyboard")).toBeInViewport({ ratio: 1 });
  // A page wider than the phone widens the viewport those two were seen in.
  expect(await read(page, "innerWidth")).toBe(PHONE.viewport.width);
  await context.close();
});

test("Close keyboard takes focus off the terminal, which lets go of Ctrl", async ({ browser }) => {
  const context = await browser.newContext(PHONE);
  const page = await context.newPage();
  await drawn(page, "terminal--driving", "dark");
  await expect(page.getByRole("button", { name: "Close keyboard" })).toBeHidden();
  await read(page, "document.documentElement.toggleAttribute('data-keyboard', true)");
  const ctrl = barKey(page, "Ctrl");
  await ctrl.tap();
  await expect(ctrl).toHaveAttribute("aria-pressed", "true");
  await barKey(page, "Close keyboard").tap();
  await expect(page.locator(".xterm-helper-textarea")).not.toBeFocused();
  await expect(ctrl).toHaveAttribute("aria-pressed", "false");
  await context.close();
});

test("a device with a keyboard has no key bar", async ({ page }) => {
  await drawn(page, "terminal--driving", "dark");
  await expect(page.getByRole("toolbar", { name: "Terminal keys" })).toHaveCount(0);
});

/** Presses Ctrl in the story's terminal and closes the page, answering the prompts it opened. */
async function closeWithCtrl(page: Page, answer: "stay" | "leave"): Promise<string[]> {
  const prompts: string[] = [];
  page.on("dialog", (dialog) => {
    prompts.push(dialog.type());
    void (answer === "stay" ? dialog.dismiss() : dialog.accept());
  });
  await page.locator(".xterm-helper-textarea").focus();
  await page.keyboard.down("Control");
  await page.close({ runBeforeUnload: true });
  return prompts;
}

test("a close asks first while Ctrl is down in a terminal, which says why once the user stays", async ({
  page,
}) => {
  await drawn(page, "terminal--driving", "dark");
  const prompts = await closeWithCtrl(page, "stay");
  await expect.poll(() => prompts).toEqual(["beforeunload"]);
  await expect(page.getByRole("status").filter({ hasText: "Ctrl+W" })).toHaveText(
    "Ctrl+W closes the tab, so the terminal can't get it.",
  );
});

test("a close never asks on a Mac, which doesn't lose Ctrl+W", async ({ browser }) => {
  const context = await browser.newContext();
  const page = await context.newPage();
  await page.addInitScript(AS_MAC);
  await drawn(page, "terminal--driving", "dark");
  const prompts = await closeWithCtrl(page, "leave");
  await expect.poll(() => page.isClosed()).toBe(true);
  expect(prompts).toEqual([]);
  await context.close();
});
