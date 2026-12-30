import { startDaemon } from "./daemon-process.ts";
import { appOrigin, restartableDaemon } from "./daemons.ts";
import { expect, test } from "./page.ts";
import { dismissNotices } from "./pairing.ts";
import { pair, thenStopped } from "./restartable.ts";

test.use({
  hasTouch: true,
  isMobile: true,
  viewport: { width: 390, height: 844 },
});

test("the approver is off until the person switches it on, and stays on until they switch it off", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const daemon = restartableDaemon();
  startDaemon(daemon);
  await thenStopped(daemon, async () => {
    await pair(page, daemon);
    const toggle = page.getByRole("switch", { name: "Use the approver" });
    await page.goto(`${appOrigin(daemon)}/settings`);
    await expect(toggle).not.toBeChecked();
    await expect(page.getByRole("region", { name: "Approver" })).toContainText(
      "Claude Code, by Bazhen's rules",
    );
    await page.getByText("Use the approver", { exact: true }).tap();
    await expect(toggle).toBeChecked();
    await page.reload();
    await expect(toggle).toBeChecked();
    await page.getByText("Use the approver", { exact: true }).tap();
    await expect(toggle).not.toBeChecked();
    await dismissNotices(daemon.home);
  });
});
