import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { createServer } from "node:http";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { type ElectronApplication, type Page, _electron } from "@playwright/test";

const PROGRAM = join(homedir(), "Applications", "Bazhen.app", "Contents", "MacOS", "Electron");
const PAGE = `<!doctype html><title>(2) Bazhen</title><h1>Stand-in</h1><script>
globalThis.keys = [];
addEventListener("keydown", (e) => keys.push((e.metaKey ? "cmd+" : "") + e.key));
</script>`;

const say = (what: string, value: unknown) =>
  console.log(`TRIAL ${what}: ${JSON.stringify(value)}`);

/** Says what `look` finds, or why it couldn't, and goes on. */
async function trial(what: string, look: () => Promise<unknown>): Promise<void> {
  try {
    say(what, await look());
  } catch (error) {
    say(`${what} FAILED`, String(error).slice(0, 600));
    process.exitCode = 1;
  }
}

/** Presses a key with Cmd as macOS itself does, through the menu bar. */
function press(key: string): void {
  const script = `tell application "System Events" to keystroke "${key}" using command down`;
  execFileSync("osascript", ["-e", script], {});
}

const seen = (app: ElectronApplication) =>
  app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().map((w) => w.isVisible()));

async function drive(app: ElectronApplication, page: Page): Promise<void> {
  await trial("notice", () => page.locator("h1").innerText());
  await sleep(15_000);
  await trial("still up after 15 s, windows visible", () => seen(app));
  await trial("name, version, menu", () =>
    app.evaluate(({ app: self, Menu }) => [
      self.getName(),
      process.versions.electron,
      Menu.getApplicationMenu()?.items.map((item) => item.label),
    ]),
  );
  await trial("renderers sandboxed", () =>
    app.evaluate(({ app: self }) =>
      self.getAppMetrics().map((metric) => [metric.type, metric.sandboxed]),
    ),
  );
  await trial("Bazhen's page once its socket answers", async () => {
    mkdirSync(join(tmpdir(), "bazhen"), { recursive: true });
    daemon.listen(join(tmpdir(), "bazhen", "bazhen.sock"));
    await page.getByRole("heading", { name: "Stand-in" }).waitFor();
    return app.evaluate(({ app: self }) => self.getBadgeCount());
  });
  await trial("Cmd keys the page was given", async () => {
    await app.evaluate(({ app: self, BrowserWindow }) => {
      self.focus({ steal: true });
      BrowserWindow.getAllWindows()[0]?.focus();
    });
    await sleep(1000);
    for (const key of ["n", "t", "w"]) press(key);
    await sleep(1000);
    return page.evaluate(() => Reflect.get(globalThis, "keys"));
  });
  await trial("scale before and after Cmd with =, =, 0", async () => {
    const scales = [await page.evaluate(() => devicePixelRatio)];
    for (const key of ["=", "=", "0"]) {
      press(key);
      await sleep(500);
      scales.push(await page.evaluate(() => devicePixelRatio));
    }
    return scales;
  });
  await trial("visible after its window is closed", async () => {
    await app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.close());
    await sleep(1000);
    return seen(app);
  });
  await trial("visible after the activate event (sent by us, not a real Dock click)", async () => {
    await app.evaluate(({ app: self }) => self.emit("activate"));
    await sleep(1000);
    return seen(app);
  });
}

const server = createServer((_request, response) => {
  response.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(PAGE);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const at = server.address();
const address = `http://127.0.0.1:${typeof at === "object" ? at?.port : ""}`;
const daemon = createServer((_request, response) => {
  response.end(JSON.stringify({ status: "ok", protocolId: "a", page: address }));
});
const app = await _electron.launch({
  executablePath: PROGRAM,
  chromiumSandbox: true,
  colorScheme: null,
});
const page = await app.firstWindow();
await page.locator("h1").waitFor();
await drive(app, page);
await trial("quits", () => app.close().then(() => true));
server.close();
daemon.close();
