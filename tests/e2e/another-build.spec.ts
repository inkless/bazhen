import type { Page, WebSocketRoute } from "@playwright/test";
import { appPage, expect, screen, test } from "./page.ts";
import { closeOpenedShells, input, run, shell } from "./shell-page.ts";
import { answerPatched } from "./support/state-route.ts";

// A page left open while the daemon is upgraded under it, and one whose browser blocks site data.

const UPDATED = "Bazhen was updated. Reload to use the new version.";
const updated = (page: Page) => page.getByText(UPDATED);

test.afterEach(({ page }) => closeOpenedShells(page));

/** Answers `/v1/health` as the daemon does, but as another build's once `upgraded()`. */
async function answerHealth(page: Page, upgraded: () => boolean): Promise<void> {
  await page.route("**/v1/health", (route) =>
    answerPatched(route, (health) =>
      upgraded() ? { ...health, protocolId: "0".repeat(64) } : health,
    ),
  );
}

/** Passes the sockets whose address matches `url` through the test, which can close them. */
async function passSockets(page: Page, url: RegExp, refusal: () => string | null = () => null) {
  const open: WebSocketRoute[] = [];
  await page.routeWebSocket(url, (ws) => {
    const refused = refusal();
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
  await expect(updated(page)).toBeVisible();
  await expect(page.getByRole("button", { name: "Reload" })).toBeVisible();
});

test("a page asks to be reloaded when a restarted daemon's state is one it can't read", async ({
  page,
}) => {
  let upgraded = false;
  await answerHealth(page, () => upgraded);
  await page.route("**/v1/state", (route) =>
    upgraded ? route.fulfill({ json: { agents: "not a list" } }) : route.fallback(),
  );
  const streams = await passSockets(page, /\/v1\/events/);
  await page.goto(appPage("/needs-you"));
  await expect.poll(() => streams.length).toBeGreaterThan(0);
  await expect(updated(page)).toHaveCount(0);
  upgraded = true;
  await streams.at(-1)?.close();
  await expect(updated(page)).toBeVisible();
});

test("a page asks to be reloaded once a terminal's view is refused as another build's", async ({
  page,
}) => {
  let upgraded = false;
  await answerHealth(page, () => upgraded);
  const streams = await passSockets(page, /\/v1\/terminals\//, () =>
    upgraded ? JSON.stringify({ type: "error", message: "this page is from another build" }) : null,
  );
  await shell(page);
  await expect(updated(page)).toHaveCount(0);
  upgraded = true;
  await Promise.all(streams.map((ws) => ws.close()));
  await expect(updated(page)).toBeVisible();
});

test("a shell opens and is typed in when the browser blocks site data", async ({ page }) => {
  // As Safari does with all cookies blocked: reaching either of the page's storages throws.
  await page.addInitScript({
    content: `for (const name of ["localStorage", "sessionStorage"])
      Object.defineProperty(window, name, {
        get() { throw new DOMException("blocked", "SecurityError"); },
      });`,
  });
  const id = await shell(page);
  await expect(input(page)).toBeFocused();
  await run(page, "echo typed-with-storage-blocked");
  await expect.poll(() => screen(page, id)).toMatch(/^typed-with-storage-blocked$/m);
});
