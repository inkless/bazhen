import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { changeTerminals, startDaemon } from "./daemon-process.ts";
import { appOrigin, restartableDaemon } from "./daemons.ts";
import { expect, test } from "./page.ts";
import { pair, thenStopped } from "./restartable.ts";

const NONE = "Bazhen finds no agent program on the computer it runs on.";
const BARE = "/usr/bin:/bin";

test("the welcome says no agent program is found until one is installed and Bazhen looks again", async ({
  page,
}) => {
  test.setTimeout(60_000);
  const daemon = restartableDaemon();
  startDaemon({ ...daemon, path: BARE });
  await thenStopped(daemon, async () => {
    await pair(page, daemon);
    await page.goto(`${appOrigin(daemon)}/needs-you`);
    const main = page.getByRole("main");
    const look = main.getByRole("button", { name: "Look again" });
    await expect(main).toContainText(NONE);
    await look.click();
    await expect(main).toContainText("Still none found.");

    const bin = join(daemon.home, "installed");
    mkdirSync(bin, { recursive: true });
    writeFileSync(join(bin, "opencode"), "#!/bin/sh\n");
    chmodSync(join(bin, "opencode"), 0o755);
    changeTerminals({ ...daemon, path: `${bin}:${BARE}` });
    await look.click();
    await expect(main).toContainText(
      "You need Claude Code, Codex or opencode on the computer Bazhen runs on.",
    );
    await expect(main).not.toContainText(NONE);
    await expect(look).toHaveCount(0);
  });
});
