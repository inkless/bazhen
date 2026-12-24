import type { Page } from "@playwright/test";
import { startDaemon, stopDaemon } from "./daemon-process.ts";
import { appOrigin, closableAgents, closeAgents, restartableDaemon } from "./daemons.ts";
import { workDir } from "./env.ts";
import { expect, test } from "./page.ts";
import { pair, thenStopped } from "./restartable.ts";

/** A config.toml whose launcher `gateway` runs `command`, which ends as Claude Code. */
const gateway = (...command: string[]) =>
  `[launchers.gateway]\ntool = "claude-code"\ncommand = ${JSON.stringify(command)}\n`;

/** Opens the form on `gateway`, in the run's folder. */
async function startThroughGateway(page: Page) {
  await page.getByRole("button", { name: "Start an agent" }).click();
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  await dialog.getByRole("textbox", { name: "Directory" }).fill(workDir());
  await dialog.getByRole("radiogroup", { name: "Harness" }).getByText("gateway").click();
  return dialog;
}

// Cookies aren't kept apart by port, so the run's own pairing would be sent to this daemon too.
test.use({ storageState: { cookies: [], origins: [] } });

test("a launcher whose command has changed runs only once the page has shown the new one", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const daemon = restartableDaemon();
  startDaemon({ ...daemon, config: gateway("env", "claude") });
  await thenStopped(daemon, async () => {
    await pair(page, daemon);
    const needsYou = `${appOrigin(daemon)}/needs-you`;
    await page.goto(needsYou);
    const first = await startThroughGateway(page);
    await expect(first).toContainText(
      "Claude Code, started with env claude. Once you start it, your agents can use it too.",
    );
    await first.getByRole("button", { name: "Start", exact: true }).click();
    await expect(page).toHaveURL(/\/agents\/agent_[0-9a-f]+$/, { timeout: 30_000 });
    const started = page.url();
    const launchers = `${appOrigin(daemon)}/v1/launchers`;
    const shown = await (await page.request.get(launchers)).text();
    expect(shown).toContain('"started":"yes"');

    stopDaemon(daemon);
    startDaemon({ ...daemon, config: gateway("env", "MOVED=1", "claude") });
    // Away from the agent's page, which reads the launchers too.
    await page.goto(needsYou);
    await expect(page.getByRole("main")).toContainText("Nothing needs you.");
    // The press beats the page's read of the new file: until then it is given the list as it was.
    await page.route(launchers, (route) =>
      route.fulfill({ contentType: "application/json", body: shown }),
    );
    const again = await startThroughGateway(page);
    await expect(again).toContainText("Claude Code, started with env claude.");
    await page.unroute(launchers);
    const agents = await closableAgents(daemon.home);
    await again.getByRole("button", { name: "Start", exact: true }).click();
    await expect(again.getByRole("alert")).toContainText("runs `env MOVED=1 claude` now");
    await expect(again).toContainText(
      "started with env MOVED=1 claude. The launcher has changed since you last started it.",
    );
    expect((await closableAgents(daemon.home)).length).toBe(agents.length);

    await again.getByRole("button", { name: "Start", exact: true }).click();
    await expect(again).toHaveCount(0, { timeout: 30_000 });
    await expect(page).toHaveURL(/\/agents\/agent_[0-9a-f]+$/);
    expect(page.url()).not.toBe(started);
    // Left to the teardown when the test fails, as its daemon may be stopped then.
    await closeAgents(daemon.home, await closableAgents(daemon.home));
  });
});
