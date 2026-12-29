import type { Page, WebSocketRoute } from "@playwright/test";
import { dropRaised, raiseApproval } from "./needs.ts";
import { appPage, daemonHome, expect, launch, screen, test, uniqueName } from "./page.ts";
import { closeOpenedShells, input, run, shell } from "./shell-page.ts";
import { answerPatched } from "./support/state-route.ts";

// A page left open while the daemon is upgraded under it, and one whose browser blocks site data.

const MISMATCH = "This page and Bazhen are different builds.";
const mismatch = (page: Page) => page.getByText(MISMATCH);

test.afterEach(({ page }) => closeOpenedShells(page));
test.afterEach(() => dropRaised());

/** Answers `/v1/health` as the daemon does, but as another build's once `upgraded()`. */
async function answerHealth(page: Page, upgraded: () => boolean): Promise<void> {
  await page.route("**/v1/health", (route) =>
    answerPatched(route, (health) =>
      upgraded() ? { ...health, protocolId: "0".repeat(64) } : health,
    ),
  );
}

/** Passes every socket the page opens through the test, which can close them as a restart does. */
async function passSockets(page: Page, refusal: (url: string) => string | null = () => null) {
  const open: WebSocketRoute[] = [];
  await page.routeWebSocket(/\/v1\//, (ws) => {
    const refused = refusal(ws.url());
    if (refused !== null) {
      ws.send(refused);
      void ws.close();
      return;
    }
    open.push(ws);
    const server = ws.connectToServer();
    ws.onMessage((message) => server.send(message));
    server.onMessage((message) => ws.send(message));
    ws.onClose(() => server.close());
    server.onClose(() => ws.close());
  });
  return open;
}

test("a page asks to be reloaded when the daemon is another build's", async ({ page }) => {
  await answerHealth(page, () => true);
  await page.goto(appPage("/needs-you"));
  await expect(mismatch(page)).toBeVisible();
  await expect(page.getByRole("button", { name: "Reload" })).toBeVisible();
});

test("a page asks to be reloaded once the daemon restarts as another build", async ({ page }) => {
  let upgraded = false;
  await answerHealth(page, () => upgraded);
  const sockets = await passSockets(page);
  await page.goto(appPage("/needs-you"));
  await expect.poll(() => sockets.length).toBeGreaterThan(0);
  await expect(mismatch(page)).toHaveCount(0);
  upgraded = true;
  await Promise.all(sockets.map((ws) => ws.close()));
  await expect(mismatch(page)).toBeVisible();
});

test("a page asks to be reloaded when the restarted daemon refuses its terminal's view", async ({
  page,
}) => {
  let upgraded = false;
  await answerHealth(page, () => upgraded);
  const refusal = JSON.stringify({
    type: "error",
    message: "Bazhen was updated. Reload the page.",
  });
  const sockets = await passSockets(page, (url) =>
    upgraded && url.includes("/v1/terminals/") ? refusal : null,
  );
  await shell(page);
  await expect(mismatch(page)).toHaveCount(0);
  upgraded = true;
  await Promise.all(sockets.map((ws) => ws.close()));
  await expect(mismatch(page)).toBeVisible();
});

/**
 * Has the page be of the build `first`, as a built one's meta says and the dev server's doesn't, and
 * the daemon's health name the same; the answer has both be of another from then on. A script puts
 * the meta in: Chromium keeps a page that a test answers itself from the machine's own sockets.
 */
async function serveBuild(page: Page, first: string): Promise<(build: string) => Promise<void>> {
  let served = first;
  const loadAs = (build: string) =>
    page.addInitScript(`globalThis.bazhenBuild = ${JSON.stringify(build)};`);
  await loadAs(first);
  await page.addInitScript(`new MutationObserver((_, observer) => {
    if (document.head === null) return;
    observer.disconnect();
    const meta = document.createElement("meta");
    Object.assign(meta, { name: "bazhen-build", content: globalThis.bazhenBuild });
    document.head.append(meta);
  }).observe(document, { childList: true, subtree: true });`);
  await page.route("**/v1/health", (route) =>
    answerPatched(route, (health) => ({ ...health, build: served })),
  );
  return async (build) => {
    await loadAs(build);
    served = build;
  };
}

const line = (page: Page) =>
  page.getByRole("main").getByRole("status").filter({ hasText: "Bazhen was updated." });

/** Each height the banner's place has had, from now on. */
const watchHeights = (page: Page) =>
  page.evaluate(`{
    globalThis.bannerHeights = [];
    const sized = new ResizeObserver(([entry]) => bannerHeights.push(entry.contentRect.height));
    sized.observe(document.querySelector(".bz-shell-banner-slot"));
  }`);
const heightsOf = (page: Page) => page.evaluate<number[]>("bannerHeights");

for (const size of [
  { width: 1280, height: 800 },
  { width: 390, height: 844 },
]) {
  test(`a page says in one row that Bazhen was updated once it is back, in the place of the banner before it, and leaves focus in the terminal, ${String(size.width)} wide`, async ({
    page,
  }) => {
    await page.setViewportSize(size);
    const update = await serveBuild(page, "one");
    const sockets = await passSockets(page);
    const id = await shell(page);
    await watchHeights(page);
    await expect.poll(() => heightsOf(page)).toEqual([0]);
    await update("two");
    await Promise.all(sockets.map((ws) => ws.close()));
    await expect(line(page)).toBeVisible();
    await expect(input(page)).toBeFocused();
    // One height for both banners: the terminal under them shrinks once.
    const height = (await line(page).boundingBox())?.height;
    expect(await heightsOf(page)).toEqual([0, height]);
    expect(height).toBeLessThan(40);
    // Reload and × stand at the line's end, whatever room its words leave.
    const box = await line(page).boundingBox();
    const close = await line(page).getByRole("button", { name: "Close" }).boundingBox();
    const reload = await line(page).getByRole("button", { name: "Reload" }).boundingBox();
    const endOf = (at: typeof box) => (at?.x ?? 0) + (at?.width ?? 0);
    expect(endOf(box) - endOf(close)).toBeLessThan(16);
    expect((close?.x ?? 0) - endOf(reload)).toBeLessThan(16);

    await line(page).getByRole("button", { name: "Close" }).click();
    await expect(line(page)).toHaveCount(0);
    await expect(input(page)).toBeFocused();
    await run(page, "echo still-here");
    await expect.poll(() => screen(page, id)).toMatch(/^still-here$/m);
  });
}

test("the reload of an updated Bazhen brings half-written words in Needs you to the new page, and stores none", async ({
  page,
}) => {
  test.slow();
  const agentId = await launch(page, uniqueName("needs"));
  const { id } = await raiseApproval(daemonHome(), agentId, "ship carried");
  const update = await serveBuild(page, "one");
  const sockets = await passSockets(page);
  await page.goto(appPage("/needs-you"));
  const card = page.locator(`[data-need="${id}"]`);
  await card.getByRole("button", { name: "Deny with a reason" }).click();
  const box = card.getByRole("textbox", { name: "Your reason" });
  await box.fill("Not on ma");
  await update("two");
  await Promise.all(sockets.map((ws) => ws.close()));
  const loaded = page.waitForEvent("load");
  await line(page).getByRole("button", { name: "Reload" }).click();
  await loaded;
  await expect(box).toHaveValue("Not on ma");
  await expect(line(page)).toHaveCount(0);
  expect(await page.evaluate("sessionStorage.length")).toBe(0);
});

test("a shell opens and is typed in, in the system's theme, when the browser blocks site data", async ({
  page,
}) => {
  // As Safari does with all cookies blocked: reaching either of the page's storages throws.
  await page.addInitScript({
    content: `for (const name of ["localStorage", "sessionStorage"])
      Object.defineProperty(window, name, {
        get() { throw new DOMException("blocked", "SecurityError"); },
      });`,
  });
  const thrown: string[] = [];
  page.on("pageerror", (error) => thrown.push(error.message));
  const id = await shell(page);
  await expect(page.locator("html")).not.toHaveAttribute("data-theme", /./);
  await expect(input(page)).toBeFocused();
  await run(page, "echo typed-with-storage-blocked");
  await expect.poll(() => screen(page, id)).toMatch(/^typed-with-storage-blocked$/m);
  expect(thrown).toEqual([]);
});
