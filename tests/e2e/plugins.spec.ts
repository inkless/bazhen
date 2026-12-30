import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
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

/** A script longer than a phone's screen, that says `word`. */
const script = (word: string) =>
  `#!/bin/sh\n${"# a line to read\n".repeat(80)}echo "it said ${word}"\n`;

test("a plugin counts only as the person confirmed it: an edit waits to be read, and Stop ends it", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const daemon = restartableDaemon();
  const folder = join(daemon.home, "config/plugins/pager");
  mkdirSync(folder, { recursive: true });
  const about = 'api = "0.1"\ntitle = "Pager"\n[alerts]\nrun = "send.sh"\n';
  writeFileSync(join(folder, "plugin.toml"), about);
  writeFileSync(join(folder, "send.sh"), script("one"), { mode: 0o700 });
  startDaemon(daemon);
  await thenStopped(daemon, async () => {
    await pair(page, daemon);
    await page.goto(`${appOrigin(daemon)}/settings`);
    const plugins = page.getByRole("region", { name: "Plugins" });
    const sheet = page.getByRole("dialog", { name: "Pager" });
    const confirm = sheet.getByRole("button", { name: "Confirm" });
    const readAndConfirm = async () => {
      // A tap scrolls to its button, which can push a sheet still sliding in back off, and so close it.
      await expect(sheet).toBeInViewport({ ratio: 1 });
      await sheet.locator(".sheet-body").evaluate((body) => body.scrollTo(0, body.scrollHeight));
      await confirm.tap();
    };

    await expect(plugins).toContainText("Waiting for you.");
    await expect(plugins.getByRole("button", { name: "Stop, pager" })).toHaveCount(0);
    await plugins.getByRole("button", { name: "Read and confirm, pager" }).tap();
    await expect(sheet).toContainText("Read to the end to confirm it.");
    await expect(confirm).toBeDisabled();
    await readAndConfirm();
    await expect(sheet).toHaveCount(0);
    await expect(plugins).toContainText("Confirmed on");

    writeFileSync(join(folder, "send.sh"), script("two"));
    await page.getByRole("button", { name: "Reload config.toml" }).tap();
    await expect(plugins).toContainText("changed since you confirmed it.");
    await expect(plugins).toContainText("What you confirmed still runs.");
    await plugins.getByRole("button", { name: "Read the change, pager" }).tap();
    await expect(sheet).toContainText('echo "it said two"');
    await readAndConfirm();
    await expect(sheet).toHaveCount(0);

    await plugins.getByRole("button", { name: "Stop, pager" }).tap();
    await expect(plugins).toContainText("Stopped.");
    await expect(plugins.getByRole("button", { name: "Stop, pager" })).toHaveCount(0);
    // Another spec counts what this daemon's inbox holds.
    await dismissNotices(daemon.home);
  });
});
