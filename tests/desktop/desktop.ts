import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { createHash } from "node:crypto";
import { type IncomingMessage, type Server, createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Duplex } from "node:stream";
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
  /** Has its API refuse whoever doesn't show `pass`; null lets all in. */
  admit(pass: string | null): void;
  close(): Promise<void>;
}

/** A small server in the daemon's place, whose every path is a page but `/away`, which leaves. */
export async function standIn(options: { port?: number; away?: string } = {}): Promise<StandIn> {
  const asked: string[] = [];
  let admitted: string | null = null;
  const isLetIn = ({ headers }: IncomingMessage) =>
    admitted === null || headers.authorization === `Bearer ${admitted}`;
  const server = createServer((request, response) => {
    if (request.url?.startsWith("/v1/") === true) {
      response.writeHead(isLetIn(request) ? 200 : 401).end();
      return;
    }
    asked.push(request.url ?? "");
    if (request.url === "/away") {
      response.writeHead(302, { location: options.away ?? "/" }).end();
      return;
    }
    response.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    response.end(PAGE);
  });
  server.on("upgrade", (request: IncomingMessage, socket: Duplex) => {
    const accept = createHash("sha1")
      .update(`${request.headers["sec-websocket-key"]}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
      .digest("base64");
    socket.end(
      isLetIn(request)
        ? `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`
        : "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n",
    );
  });
  const port = await listening(server, options.port ?? 0);
  return {
    origin: `http://127.0.0.1:${port}`,
    host: `127.0.0.1:${port}`,
    asked,
    admit(pass) {
      admitted = pass;
    },
    close: () => closed(server),
  };
}

async function listening(server: Server, port: number) {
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
  /** Starts the app, or the one installed at `program`, beside a daemon whose page is at `page`, or none. */
  launch(page?: string, program?: string): Promise<Desktop>;
  /** Has a daemon run whose page is at `page`, in place of one before it; "older" names no page. */
  daemon(page: string): Promise<void>;
  /** Has the daemon's socket give this pass; before, it has no such route. */
  gives(pass: string): void;
  /** How often its socket was asked for one. */
  asks(): number;
  /** Stops that daemon. */
  stopDaemon(): Promise<void>;
  /** Installs the app for the test's own home, or removes it, and gives that home's data folder. */
  installer(what: "install" | "remove"): string;
  /** Starts the app once more beside the running one and waits for that start to end. */
  again(): { readonly status: number | null; readonly said: string };
}

type Recorded = { opened: string[]; counts: number[] };

declare global {
  /** In the app: what it asked the system for. */
  var recorded: Recorded;
  /** In the app: the pages the window went to, once a test asks for them. */
  var went: string[];
  /** In the app: how often a page's process ended, once a test asks for it. */
  var ended: number;
  /** In the stand-in's page: the chords it was given. */
  var keys: string[];
}

export const test = playwrightTest.extend<DesktopOptions & { desktop: Launcher }>({
  session: ["x11", { option: true }],
  desktop: async ({ session }, use) => {
    const home = mkdtempSync(join(tmpdir(), "bazhen-desktop-"));
    const run = join(home, "run");
    mkdirSync(join(run, "bazhen"), { recursive: true });
    let health = "";
    let daemon: Server | null = null;
    let pass: string | null = null;
    let asks = 0;
    const startDaemon = async (page: string) => {
      health = JSON.stringify({ status: "ok", protocolId: "a", ...(page !== "older" && { page }) });
      if (daemon !== null) return;
      const started = createServer((asked, answer) => {
        if (asked.url !== "/v1/pass/desktop") {
          answer.end(health);
          return;
        }
        asks += 1;
        if (pass === null) answer.writeHead(404).end();
        else answer.end(JSON.stringify({ pass, expiresInMs: 600_000 }));
      });
      daemon = started;
      await new Promise<void>((resolve) => {
        started.listen(join(run, "bazhen", "bazhen.sock"), resolve);
      });
    };
    const stopDaemon = async () => {
      if (daemon !== null) await closed(daemon);
      daemon = null;
    };
    const env = {
      ...displayOf(session),
      HOME: home,
      LANG: "C.UTF-8",
      PATH: process.env["PATH"] ?? "",
      XDG_CONFIG_HOME: join(home, "config"),
      // The test's own, as the daemon's socket is in it.
      XDG_RUNTIME_DIR: run,
      XDG_SESSION_TYPE: session,
    };
    const started: ElectronApplication[] = [];
    await use({
      daemon: startDaemon,
      gives(next) {
        pass = next;
      },
      asks: () => asks,
      stopDaemon,
      async launch(page, program) {
        if (page !== undefined) await startDaemon(page);
        const app = await _electron.launch({
          executablePath: program ?? PROGRAM,
          args: program === undefined ? [APP] : [],
          chromiumSandbox: true,
          // Or Playwright tells the page the system is light, whatever the app says.
          colorScheme: null,
          env,
        });
        started.push(app);
        const window = await app.firstWindow();
        if (page?.startsWith("http:") === true) await window.waitForURL(`${page}/`);
        return desktop(app, window);
      },
      again() {
        const { status, stderr, error } = spawnSync(PROGRAM, [APP], { env, encoding: "utf8" });
        if (error !== undefined) throw error;
        return { status, said: stderr };
      },
      installer(what) {
        const share = join(home, "share");
        const script = join(APP, "dist", "install", "main.js");
        execFileSync(process.execPath, [script, what], { env: { ...env, XDG_DATA_HOME: share } });
        return share;
      },
    });
    for (const app of started) await app.close();
    await stopDaemon();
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
  if (session === "x11") return { DISPLAY: `:${name}` };
  // By its path, as the app's runtime folder is another.
  return { WAYLAND_DISPLAY: join(process.env["XDG_RUNTIME_DIR"] ?? "", name) };
}
