import type { Page } from "@playwright/test";
import { startDaemon, stopDaemon } from "./daemon-process.ts";
import { appOrigin, restartableDaemon, type RestartableDaemon } from "./daemons.ts";
import { expect, test } from "./page.ts";
import { dismissNotices, issueCode } from "./pairing.ts";

const DOWN = "Can't reach Bazhen. Showing what it last said.";

/**
 * Pairs `page`'s browser with `daemon` through its app's origin, as global setup pairs the run's,
 * and dismisses the notice the pairing raised, so Needs you shows nothing.
 */
async function pair(page: Page, daemon: RestartableDaemon): Promise<void> {
  const origin = appOrigin(daemon);
  const res = await page.context().request.post(`${origin}/v1/pairing`, {
    headers: { origin },
    data: { code: await issueCode(daemon.home), name: "e2e restartable" },
  });
  expect(res.ok(), await res.text()).toBe(true);
  const paired: unknown = await res.json();
  await dismissNotices(daemon.home, String(Reflect.get(Object(paired), "deviceId")));
}

const said = (error: unknown) => (error instanceof Error ? error.message : String(error));

/**
 * Runs `body`, then stops `daemon` whatever it did. When both fail, both are thrown, so a stop that
 * fails can't hide what failed the test.
 */
async function thenStopped(daemon: RestartableDaemon, body: () => Promise<void>): Promise<void> {
  try {
    await body();
  } catch (error) {
    try {
      stopDaemon(daemon);
    } catch (stopping) {
      throw new AggregateError(
        [error, stopping],
        `${said(error)}\nand then its daemon didn't stop: ${said(stopping)}`,
        { cause: stopping },
      );
    }
    throw error;
  }
  stopDaemon(daemon);
}

test.describe("when the daemon goes and comes back", () => {
  // Cookies aren't kept apart by port, so the run's own pairing would be sent to this daemon too.
  test.use({ storageState: { cookies: [], origins: [] } });

  test("the new app says it can't reach Bazhen while its daemon is stopped, and stops saying so once it's back", async ({
    page,
  }) => {
    test.setTimeout(60_000);
    const daemon = restartableDaemon();
    startDaemon(daemon);
    await thenStopped(daemon, async () => {
      await pair(page, daemon);
      await page.goto(`${appOrigin(daemon)}/needs-you`);
      const centre = page.getByRole("main");
      const banner = centre.getByRole("status").filter({ hasText: /Bazhen/ });
      await expect(centre).toContainText("Nothing needs you.");
      await expect(banner).toHaveCount(0);

      stopDaemon(daemon);
      await expect(banner).toHaveText(DOWN);
      await expect(centre).toContainText("Nothing needs you.");

      startDaemon(daemon);
      const started = Date.now();
      await expect(banner).toHaveCount(0);
      test.info().annotations.push({
        type: "reconnected",
        description: `${Date.now() - started} ms after the daemon answered again`,
      });
    });
  });
});
