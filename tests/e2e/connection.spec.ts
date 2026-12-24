import { startDaemon, stopDaemon } from "./daemon-process.ts";
import { appOrigin, restartableDaemon } from "./daemons.ts";
import { appPage, daemonHome, expect, test } from "./page.ts";
import { dismissNotices, issueCode } from "./pairing.ts";
import { pair, thenStopped } from "./restartable.ts";

const DOWN = "Can't reach Bazhen. Showing what it last said.";

test.describe("an unpaired browser", () => {
  test.use({ storageState: { cookies: [], origins: [] } });

  test("pairs with a code in the new app, lands on the page it asked for, and stays paired", async ({
    page,
  }) => {
    await page.goto(appPage("/settings"));
    const code = page.getByLabel("Code");
    const pairs = page.getByRole("button", { name: "Pair" });
    await expect(code).toBeFocused();
    await code.fill("AAAA-AAAA");
    await pairs.click();
    await expect(page.getByRole("alert")).toContainText("wrong, used or expired");

    await code.fill(await issueCode(daemonHome()));
    await page.getByLabel("Device name").fill("e2e form");
    const answered = page.waitForResponse("**/v1/pairing");
    await pairs.click();
    const paired: unknown = await (await answered).json();
    await dismissNotices(daemonHome(), String(Reflect.get(Object(paired), "deviceId")));
    await expect(page.getByRole("heading", { name: "Settings", exact: true })).toBeVisible();

    await page.reload();
    await expect(page.getByRole("heading", { name: "Settings", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Pair this browser" })).toHaveCount(0);
  });
});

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
