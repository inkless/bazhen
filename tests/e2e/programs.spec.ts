import { chmodSync, writeFileSync } from "node:fs";
import { startDaemon } from "./daemon-process.ts";
import { appOrigin, restartableDaemon } from "./daemons.ts";
import { expect, test } from "./page.ts";
import { dismissNotices } from "./pairing.ts";
import { pair, thenStopped } from "./restartable.ts";

// A phone, and with no cookie: the run's own pairing would be sent to this daemon too.
test.use({
  storageState: { cookies: [], origins: [] },
  hasTouch: true,
  isMobile: true,
  viewport: { width: 390, height: 844 },
});

/** A script longer than a phone's screen, that says `word`. */
const script = (word: string) =>
  `#!/bin/sh\n${"# a line to read\n".repeat(80)}echo "it said ${word}"\n`;

test("a program runs only as the person confirmed it: an edit waits to be read, and Stop ends it", async ({
  page,
}, testInfo) => {
  test.setTimeout(120_000);
  const file = testInfo.outputPath("notify");
  writeFileSync(file, script("one"));
  chmodSync(file, 0o700);
  const daemon = restartableDaemon();
  startDaemon({ ...daemon, config: `[programs.notify]\nfile = "${file}"\n` });
  await thenStopped(daemon, async () => {
    await pair(page, daemon);
    await page.goto(`${appOrigin(daemon)}/settings`);
    const programs = page.getByRole("region", { name: "Programs" });
    const sheet = page.getByRole("dialog", { name: "notify" });
    const confirm = sheet.getByRole("button", { name: "Confirm" });
    const tried = programs.getByRole("group", { name: "Output" });

    await expect(programs).toContainText("Waiting for you.");
    await expect(programs.getByRole("button", { name: "Try, notify" })).toHaveCount(0);
    await programs.getByRole("button", { name: "Read and confirm, notify" }).tap();
    await expect(sheet).toContainText("Read to the end to confirm it.");
    await expect(confirm).toBeDisabled();
    await sheet.locator(".sheet-body").evaluate((body) => body.scrollTo(0, body.scrollHeight));
    await confirm.tap();
    await expect(sheet).toHaveCount(0);

    await programs.getByRole("button", { name: "Try, notify" }).tap();
    await expect(tried).toHaveText("it said one");

    writeFileSync(file, script("two"));
    await page.reload();
    await expect(programs).toContainText("Its text changed since you confirmed it.", {
      timeout: 40_000,
    });
    await programs.getByRole("button", { name: "Try, notify" }).tap();
    await expect(tried).toHaveText("it said one");

    await programs.getByRole("button", { name: "Read the change, notify" }).tap();
    await expect(sheet).toContainText('echo "it said two"');
    await sheet.locator(".sheet-body").evaluate((body) => body.scrollTo(0, body.scrollHeight));
    await confirm.tap();
    await expect(sheet).toHaveCount(0);
    await programs.getByRole("button", { name: "Try, notify" }).tap();
    await expect(tried).toHaveText("it said two");

    await programs.getByRole("button", { name: "Stop, notify" }).tap();
    await expect(programs).toContainText("Stopped.");
    await expect(programs.getByRole("button", { name: "Try, notify" })).toHaveCount(0);
    // Another spec counts what this daemon's inbox holds.
    await dismissNotices(daemon.home);
  });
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
