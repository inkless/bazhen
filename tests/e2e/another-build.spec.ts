import type { Page, WebSocketRoute } from "@playwright/test";
import { appPage, expect, screen, test } from "./page.ts";
import { closeOpenedShells, input, run, shell } from "./shell-page.ts";
import { answerPatched } from "./support/state-route.ts";

// A page left open while the daemon is upgraded under it, and one whose browser blocks site data.

const MISMATCH = "This page and Bazhen are different builds.";
const mismatch = (page: Page) => page.getByText(MISMATCH);

test.afterEach(({ page }) => closeOpenedShells(page));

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
  const refusal = JSON.stringify({ type: "error", message: "this page is from another build" });
  const sockets = await passSockets(page, (url) =>
    upgraded && url.includes("/v1/terminals/") ? refusal : null,
  );
  await shell(page);
  await expect(mismatch(page)).toHaveCount(0);
  upgraded = true;
  await Promise.all(sockets.map((ws) => ws.close()));
  await expect(mismatch(page)).toBeVisible();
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
