import { existsSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { startDaemon, stopDaemon } from "./daemon-process.ts";
import { appOrigin, closableAgents, closeAgents, restartableDaemon } from "./daemons.ts";
import { workDir } from "./env.ts";
import { expect, test } from "./page.ts";
import { passOf } from "./pairing.ts";
import { pair, thenStopped } from "./restartable.ts";

/** A config.toml whose launcher `gateway` runs `command`, which ends as Claude Code. */
const gateway = (...command: string[]) =>
  `[launchers.gateway]\ntool = "claude-code"\ncommand = ${JSON.stringify(command)}\n`;

/** Opens the form on `gateway`, in the run's folder. */
async function startThroughGateway(page: Page) {
  await page.getByRole("button", { name: "Start an agent" }).click();
  const dialog = page.getByRole("dialog", { name: "Start an agent" });
  await dialog.getByRole("textbox", { name: "Directory" }).fill(workDir());
  await dialog.getByRole("button", { name: "Start with" }).click();
  await page.getByRole("option", { name: "gateway" }).click();
  return dialog;
}

test("a launcher whose command has changed runs only once the page has shown the new one", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const daemon = restartableDaemon();
  startDaemon({ ...daemon, config: gateway("env", "claude") });
  await thenStopped(daemon, async () => {
    const key = await pair(page, daemon);
    const needsYou = `${appOrigin(daemon)}/needs-you`;
    await page.goto(needsYou);
    const first = await startThroughGateway(page);
    await expect(first).toContainText("Claude Code, started with env claude.");
    await first.getByRole("button", { name: "Start", exact: true }).click();
    await expect(page).toHaveURL(/\/agents\/agent_[0-9a-f]+$/, { timeout: 30_000 });
    const started = page.url();
    const launchers = `${appOrigin(daemon)}/v1/launchers`;
    const shown = await (await page.request.get(launchers, { headers: await passOf(key) })).text();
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

/** What an opencode server on another computer says, by the path it is asked for. */
const FAR: Readonly<Record<string, unknown>> = {
  "/api/info": { version: "2.5.1" },
  "/api/session/active": { data: { ses_2: {} } },
  "/api/session": {
    data: [
      {
        id: "ses_2",
        title: "Fix the login page",
        location: { directory: "/work/lark/web" },
        time: { updated: Date.now() - 3_600_000 },
        projectID: "p1",
      },
    ],
  },
  "/api/project": [{ id: "p1", canonical: "/work/lark" }],
  "/api/plugin": { data: [{ id: "one" }] },
  "/api/model": {
    data: [{ providerID: "maker", id: "big", variants: [{ id: "low" }, { id: "high" }] }],
  },
};

test("a launcher of another computer runs nothing before Look, connects only by Connect, then shows what is there", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const asked: string[] = [];
  let passesFolderOn = true;
  const far = createServer((request, response) => {
    const { pathname, searchParams } = new URL(request.url ?? "/", "http://far");
    asked.push(pathname);
    // As opencode does: the folder the request names, else the one its server was started in.
    const named = passesFolderOn ? searchParams.get("location[directory]") : null;
    const body =
      pathname === "/api/location" ? { directory: named ?? "/work/lark" } : FAR[pathname];
    response.writeHead(body === undefined ? 404 : 200, { "content-type": "application/json" });
    response.end(JSON.stringify(body ?? {}));
  });
  await new Promise<void>((resolve) => far.listen(0, "127.0.0.1", resolve));
  const at = far.address();
  if (typeof at !== "object" || at === null) throw new Error("no port");
  // The way there is closed while its file isn't where `look` reads it.
  const [found, closed] = [join(workDir(), "found.json"), join(workDir(), "closed.json")];
  writeFileSync(closed, JSON.stringify({ url: `http://127.0.0.1:${at.port}` }));
  const daemon = restartableDaemon();
  const [look, connect] = [
    ["cat", found],
    ["mv", closed, found],
  ].map((command) => JSON.stringify(command));
  const config = `[launchers.devbox]\ntool = "opencode"\nlook = ${look}\nconnect = ${connect}\nremote = true\n`;
  try {
    startDaemon({ ...daemon, config });
    await thenStopped(daemon, async () => {
      await pair(page, daemon);
      await page.goto(`${appOrigin(daemon)}/needs-you`);
      await page.getByRole("button", { name: "Start an agent" }).click();
      const dialog = page.getByRole("dialog", { name: "Start an agent" });
      await dialog.getByRole("button", { name: "Start with" }).click();
      await page.getByRole("option", { name: "devbox remote" }).click();
      await expect(dialog).toContainText(
        `Look runs cat ${found}. Connect, when you press it, runs mv ${closed} ${found}.`,
      );
      await expect(dialog.getByRole("button", { name: "Connect" })).toHaveCount(0);

      await dialog.getByRole("button", { name: "Look" }).click();
      await expect(dialog).toContainText("devbox isn't connected.", { timeout: 30_000 });
      await expect(dialog).toContainText(`Connect runs mv ${closed} ${found}.`);
      expect([existsSync(closed), asked]).toEqual([true, []]);

      await dialog.getByRole("button", { name: "Connect" }).click();
      const repository = dialog.getByRole("textbox", { name: "Repository on devbox" });
      await expect(repository).toHaveValue("/work/lark", { timeout: 30_000 });
      await dialog.getByRole("button", { name: /^Model:/ }).click();
      await expect(page.getByRole("option")).toHaveText(["Default", "maker/big"]);
      await page.getByRole("option", { name: "maker/big" }).click();
      await dialog.getByRole("button", { name: /^Effort:/ }).click();
      await expect(page.getByRole("option")).toHaveText(["Default", "low", "high"]);
      await page.keyboard.press("Escape");

      passesFolderOn = false;
      await repository.fill("/work/fernhill");
      await expect(dialog.getByRole("alert")).toHaveText(
        "Reached devbox, but opencode there would work in /work/lark, not in /work/fernhill. " +
          "Start it in /work/lark, or have the connection there pass the folder on",
      );

      await dialog.getByRole("tab", { name: "Existing session" }).click();
      const session = dialog.getByRole("button", { name: "Fix the login page" });
      await expect(session).toContainText("/work/lark/web · working");
      await expect(dialog.getByRole("button", { name: "Open", exact: true })).toBeDisabled();
      await session.click();
      await expect(dialog.getByRole("button", { name: "Open", exact: true })).toBeEnabled();
    });
  } finally {
    far.closeAllConnections();
    far.close();
  }
});
