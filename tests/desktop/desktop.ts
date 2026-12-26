import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { type Server, createServer } from "node:http";
import type { Server as NetServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  type ElectronApplication,
  type Page,
  _electron,
  expect,
  test as playwrightTest,
} from "@playwright/test";

const APP = fileURLToPath(new URL("../../apps/electron", import.meta.url));
const PROGRAM = join(APP, "node_modules/electron/dist/electron");
const DISPOSABLE = "/etc/bazhen-disposable-host";

/** Throws unless this host exists to be thrown away: elsewhere the windows open on someone's desktop. */
export function requireDisposableHost(marker: string = DISPOSABLE): void {
  if (existsSync(marker)) return;
  throw new Error(
    `${marker} is missing: the desktop suite opens windows, so it runs only in a container, by ` +
      "make test-real ARGS=desktop, or on a CI runner.",
  );
}

export interface DesktopOptions {
  session: "x11" | "wayland";
}

/** A page of Bazhen's stand-in, and what the server was asked for. */
export interface StandIn {
  readonly origin: string;
  readonly host: string;
  readonly asked: string[];
  close(): Promise<void>;
}

/** A small server in the daemon's place, whose every path is a page but `/away`, which leaves. */
export async function standIn(options: { port?: number; away?: string } = {}): Promise<StandIn> {
  const asked: string[] = [];
  const server = createServer((request, response) => {
    asked.push(request.url ?? "");
    if (request.url === "/away") {
      response.writeHead(302, { location: options.away ?? "/" }).end();
      return;
    }
    response.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    response.end(PAGE);
  });
  const port = await listening(server, options.port ?? 0);
  return {
    origin: `http://127.0.0.1:${port}`,
    host: `127.0.0.1:${port}`,
    asked,
    close: () => closed(server),
  };
}

export async function listening(server: NetServer, port = 0) {
  await new Promise<void>((resolve) => server.listen(port, "127.0.0.1", resolve));
  const address = server.address();
  if (address === null || typeof address === "string") throw new Error("the server has no port");
  return address.port;
}

const closed = (server: Server) =>
  new Promise<void>((resolve) => {
    server.close(() => resolve());
    server.closeAllConnections();
  });

const PAGE = `<!doctype html>
<meta charset="utf-8">
<title>Bazhen</title>
<style>:root { color-scheme: light dark } body { font: 16px/1.5 sans-serif; margin: 24px }</style>
<h1>Stand-in</h1>
<textarea aria-label="Terminal" rows="4" cols="60"></textarea>
<iframe title="A file" sandbox="" srcdoc="<p>written into the page</p>"></iframe>
<script>
  window.keys = [];
  addEventListener("keydown", (event) => {
    const held = ["Control", "Alt", "Shift", "Meta"].filter((key) => event.getModifierState(key));
    if (!held.includes(event.key)) window.keys.push([...held, event.key].join("+"));
  });
</script>`;

/** The app, started, its window's page, and what it asked the system for. */
export interface Desktop {
  readonly app: ElectronApplication;
  readonly page: Page;
  /** The addresses it gave the person's browser. */
  readonly opened: () => Promise<readonly string[]>;
  /** The counts it put on its icon. */
  readonly counts: () => Promise<readonly number[]>;
  /** The process of the window's page. */
  pagePid(): Promise<number>;
}

/** Starts the app and tells of its windows, in a home of the test's own. */
export interface Launcher {
  /** Starts the app, with `origin` as the address it kept, or none. */
  launch(origin?: string): Promise<Desktop>;
  /** Starts the app once more beside the running one and waits for that start to end. */
  again(): { readonly status: number | null; readonly said: string };
  /** The address the app keeps for its next start. */
  kept(): string;
}

type Recorded = { opened: string[]; counts: number[] };

declare global {
  /** In the app: what it asked the system for. */
  var recorded: Recorded;
  /** In the stand-in's page: the chords it was given. */
  var keys: string[];
}

export const test = playwrightTest.extend<DesktopOptions & { desktop: Launcher }>({
  session: ["x11", { option: true }],
  desktop: async ({ session }, use) => {
    const home = mkdtempSync(join(tmpdir(), "bazhen-desktop-"));
    const addressFile = join(home, "config", "Bazhen", "address.json");
    const env = {
      ...displayOf(session),
      HOME: home,
      LANG: "C.UTF-8",
      PATH: process.env["PATH"] ?? "",
      XDG_CONFIG_HOME: join(home, "config"),
      XDG_RUNTIME_DIR: process.env["XDG_RUNTIME_DIR"] ?? "",
      XDG_SESSION_TYPE: session,
    };
    const started: ElectronApplication[] = [];
    await use({
      async launch(origin) {
        if (origin !== undefined) {
          mkdirSync(join(home, "config", "Bazhen"), { recursive: true });
          writeFileSync(addressFile, JSON.stringify({ origin }));
        }
        const app = await _electron.launch({
          executablePath: PROGRAM,
          args: [APP],
          chromiumSandbox: true,
          // Or Playwright tells the page the system is light, whatever the app says.
          colorScheme: null,
          env,
        });
        started.push(app);
        const page = await app.firstWindow();
        return desktop(app, page);
      },
      again() {
        const { status, stderr, error } = spawnSync(PROGRAM, [APP], { env, encoding: "utf8" });
        if (error !== undefined) throw error;
        return { status, said: stderr };
      },
      kept: () => readFileSync(addressFile, "utf8"),
    });
    for (const app of started) await app.close();
    rmSync(home, { recursive: true, force: true });
  },
});

export { expect };

async function desktop(app: ElectronApplication, page: Page): Promise<Desktop> {
  // Neither a browser nor a dock is there to take these, so the test keeps them.
  await app.evaluate(({ app: electronApp, shell }) => {
    globalThis.recorded = { opened: [], counts: [] };
    shell.openExternal = (url) => {
      globalThis.recorded.opened.push(url);
      return Promise.resolve();
    };
    electronApp.setBadgeCount = (count = 0) => {
      globalThis.recorded.counts.push(count);
      return true;
    };
  });
  const recorded = () => app.evaluate(() => globalThis.recorded);
  return {
    app,
    page,
    opened: async () => (await recorded()).opened,
    counts: async () => (await recorded()).counts,
    pagePid: () =>
      app.evaluate(
        ({ BrowserWindow }) => BrowserWindow.getAllWindows()[0]?.webContents.getOSProcessId() ?? 0,
      ),
  };
}

/** Where a session's windows open, as the servers in playwright.config.ts said. */
function displayOf(session: DesktopOptions["session"]): Record<string, string> {
  const name = process.env[session === "x11" ? "BAZHEN_TEST_X11" : "BAZHEN_TEST_WAYLAND"];
  if (name === undefined) throw new Error(`no ${session} display was started`);
  return session === "x11" ? { DISPLAY: `:${name}` } : { WAYLAND_DISPLAY: name };
}
