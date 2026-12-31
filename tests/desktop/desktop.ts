import { type ChildProcess, execFileSync, spawn, spawnSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { type IncomingMessage, type Server, createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import type { Duplex } from "node:stream";
import { fileURLToPath } from "node:url";
import {
  type ElectronApplication,
  type Page,
  _electron,
  expect,
  test as playwrightTest,
} from "@playwright/test";

/** The version the app speaks, as `apps/electron/src/version.ts` has it. */
export const VERSION = 1;
export const APP = fileURLToPath(new URL("../../apps/electron", import.meta.url));
const PROGRAM = join(APP, "node_modules/electron/dist/electron");
const STAND_IN_SSH = fileURLToPath(new URL("ssh.mjs", import.meta.url));
const BESIDE_IT = fileURLToPath(new URL("alone.mjs", import.meta.url));
const NEIGHBOUR = fileURLToPath(new URL("neighbour.mjs", import.meta.url));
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

/**
 * For a test of what the app does with its pages and with Bazhen, whatever draws its window: it takes
 * its time, and runs on X11 alone.
 */
export const ONCE = { tag: "@once" };

/** Which daemon this computer's is. */
export const HOME_ID = `host_${"0".repeat(32)}`;

/** A page of Bazhen's stand-in, and what the server was asked for. */
export interface StandIn {
  readonly origin: string;
  readonly host: string;
  readonly asked: string[];
  /** The passes its API was shown. */
  readonly shown: (string | undefined)[];
  /** Has its API refuse whoever doesn't show `pass`; null lets all in. */
  admit(pass: string | null): void;
  /** Has its pages end with `html` from now on. */
  adds(html: string): void;
  /** Has config.toml give the action that shows all projects these keys from now on. */
  binds(...chords: string[]): void;
  /** Has its pages, from the next on, not know what the app gives them, as an older Bazhen's. */
  ages(): void;
  /** Has what takes a device off its list send whoever asks on to `url`. */
  sendsOn(url: string): void;
  close(): Promise<void>;
}

/** The web app as `make web-build` left it. */
const BUILT = fileURLToPath(new URL("../../apps/web/dist", import.meta.url));
const KINDS: Readonly<Record<string, string>> = { css: "text/css", js: "text/javascript" };

/**
 * A small server in the daemon's place, whose every path is a page but `/away`, which leaves, and
 * `/to/<address>`, which leaves for that. With
 * `isBuilt` that page is Bazhen's own, which finds no daemon behind it.
 */
export async function standIn(
  options: { port?: number; away?: string; isBuilt?: boolean } = {},
): Promise<StandIn> {
  const asked: string[] = [];
  const shown: (string | undefined)[] = [];
  let admitted: string | null = null;
  let added = "";
  let listens = LISTENS;
  let elsewhere: string | null = null;
  let chords: string[] = [];
  const isLetIn = ({ headers }: IncomingMessage) =>
    admitted === null || headers.authorization === `Bearer ${admitted}`;
  const server = createServer((request, response) => {
    if (request.url?.startsWith("/v1/") === true) {
      if (request.url !== "/v1/health") shown.push(request.headers.authorization);
      if (request.url.startsWith("/v1/devices")) {
        asked.push(request.url);
        if (elsewhere !== null && request.url.endsWith("/revoke")) {
          response.writeHead(307, { location: elsewhere }).end();
          return;
        }
        response.end(JSON.stringify({ devices: [], thisDevice: "dev_app" }));
        return;
      }
      if (request.url.startsWith("/v1/computers/")) {
        asked.push(request.url);
        response.writeHead(isLetIn(request) ? 204 : 401).end();
        return;
      }
      const app = [{ action: "project.all", chords }];
      response.writeHead(isLetIn(request) ? 200 : 401);
      response.end(request.url === "/v1/keys" ? JSON.stringify({ app }) : undefined);
      return;
    }
    asked.push(request.url ?? "");
    if (request.url === "/away") {
      response.writeHead(302, { location: options.away ?? "/" }).end();
      return;
    }
    if (request.url?.startsWith("/to/") === true) {
      const location = decodeURIComponent(request.url.slice("/to/".length));
      response.writeHead(302, { location }).end();
      return;
    }
    if (options.isBuilt === true) {
      const { pathname } = new URL(request.url ?? "/", "http://localhost");
      const file = join(BUILT, pathname);
      const isFile = extname(pathname) !== "" && existsSync(file);
      const kind = isFile ? KINDS[extname(pathname).slice(1)] : "text/html; charset=utf-8";
      response.writeHead(200, { "content-type": kind ?? "application/octet-stream" });
      response.end(readFileSync(isFile ? file : join(BUILT, "index.html")));
      return;
    }
    response.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    response.end(PAGE + listens + added);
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
    // What the page sent already has to be read, or the socket never ends, nor the server.
    socket.resume();
  });
  const port = await listening(server, options.port ?? 0);
  return {
    origin: `http://127.0.0.1:${port}`,
    host: `127.0.0.1:${port}`,
    asked,
    shown,
    admit(pass) {
      admitted = pass;
    },
    adds(html) {
      added = html;
    },
    binds(...given) {
      chords = given;
    },
    ages() {
      listens = "";
    },
    sendsOn(url) {
      elsewhere = url;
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
<a href="bazhen-app:add">Add a computer</a>
<a href="bazhen-app:manage">Manage computers</a>
<iframe title="A file" sandbox="" srcdoc="<p>written into the page</p>"></iframe>
<script>
  window.keys = [];
  addEventListener("keydown", (event) => {
    const held = ["Control", "Alt", "Shift", "Meta"].filter((key) => event.getModifierState(key));
    if (!held.includes(event.key)) window.keys.push([...held, event.key].join("+"));
  });
</script>`;

/** Hears the app as Bazhen's page does, where the app gave it the means. */
const LISTENS = `<script>
  window.openings = [];
  window.bazhenDesktop?.listen({
    computers: (now) => (window.computers = now),
    open: (what) => window.openings.push(what),
  });
</script>`;

/** What the app gives this computer's page, as `apps/electron/src/desktop-bridge.ts` has it. */
interface Bridge {
  appVersion(): Promise<string>;
  add(destination: string, name: string | null): Promise<unknown>;
  edit(id: string, name: string, destination: string): Promise<unknown>;
  giveUp(): Promise<void>;
  move(id: string, to: number): Promise<void>;
  remove(id: string): Promise<void>;
}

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

/** What the stand-in for ssh finds at another computer. */
export interface Elsewhere {
  readonly daemonId: string;
  readonly name?: string;
  /** Where its Bazhen serves its page. */
  readonly port: number;
  /** The version it speaks; 1 where it isn't given. */
  readonly v?: number;
  readonly pass: string;
  readonly refused?: { readonly code: string; readonly message: string };
  /** Nothing answers there. */
  readonly isGone?: boolean;
  /** How long it takes to answer, in milliseconds. */
  readonly takes?: number;
}

/** Starts the app and tells of its windows, in a home of the test's own. */
export interface Launcher {
  /** Starts the app, or the one installed at `program`, beside a daemon whose page is at `page`, or none. */
  launch(page?: string, program?: string): Promise<Desktop>;
  /**
   * Has a daemon of version `v` run whose page is at `page`, in place of one before it; "older"
   * names no page, and one of no `v` says none.
   */
  daemon(page: string, v?: number): Promise<void>;
  /** Has the daemon's socket give this pass; before, it has no such route. */
  gives(pass: string): void;
  /** How often its socket was asked for one. */
  asks(): number;
  /** Stops that daemon. */
  stopDaemon(): Promise<void>;
  /** Installs the app for the test's own home, or removes it, and gives that home's data folder. */
  installer(what: "install" | "remove"): string;
  /** Has ssh reach `computer` by `destination` from now on. */
  other(destination: string, computer: Elsewhere): void;
  /** What the app said to the other computers so far, each line as it was. */
  toldOthers(): string;
  /** The person's home folder. */
  readonly home: string;
  /** The folder the app keeps its data in. */
  readonly data: string;
  /**
   * Starts the app with no Playwright in it, which answers a page's dialogs, takes its downloads
   * before the app is asked, and has a page think it is in sight. Gives what became of each download
   * so far, and what hides the window.
   */
  alone(): { readonly downloads: () => readonly string[]; readonly hide: () => void };
  /** Starts another program with a window, and gives what has it take the keyboard. */
  neighbour(): Promise<() => void>;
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
  /** In the app: what it drew of a page's colour and title, once a test asks for it. */
  var drawn: { colours: string[]; titles: string[] };
  /** In the stand-in's page: the chords it was given. */
  var keys: string[];
  /** In this computer's page: what the app gives it, and in no other. */
  var bazhenDesktop: Bridge | undefined;
  /** In the stand-in's page: the computers as the app told them last. */
  var computers: { others: { id: string; name: string; isAway: boolean }[] } | undefined;
  /** In the stand-in's page: the dialogs the app asked it to open. */
  var openings: unknown[];
  /** In a page of the stand-in's that takes them: what the menu asked of it. */
  var picked: string[] | undefined;
}

export const test = playwrightTest.extend<DesktopOptions & { desktop: Launcher }>({
  session: ["x11", { option: true }],
  desktop: async ({ session }, use) => {
    const home = mkdtempSync(join(tmpdir(), "bazhen-desktop-"));
    const run = join(home, "run");
    mkdirSync(join(run, "bazhen"), { recursive: true });
    const bin = join(home, "bin");
    mkdirSync(bin);
    copyFileSync(STAND_IN_SSH, join(bin, "ssh.mjs"));
    writeFileSync(
      join(bin, "ssh"),
      `#!/bin/sh\nexec "${process.execPath}" "${bin}/ssh.mjs" "$@"\n`,
    );
    chmodSync(join(bin, "ssh"), 0o755);
    writeFileSync(join(bin, "said"), "");
    let health = "";
    let daemon: Server | null = null;
    let pass: string | null = null;
    let asks = 0;
    const startDaemon = async (page: string, v?: number) => {
      health = JSON.stringify({
        status: "ok",
        protocolId: "a",
        v,
        ...(page !== "older" && { page, daemonId: HOME_ID, computerName: "PC" }),
      });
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
      // Where nothing listens: an app that brings a release would ask GitHub for a newer one.
      HTTPS_PROXY: "http://127.0.0.1:9",
      LANG: "C.UTF-8",
      PATH: `${bin}:${process.env["PATH"] ?? ""}`,
      XDG_CONFIG_HOME: join(home, "config"),
      // The test's own, as the daemon's socket is in it.
      XDG_RUNTIME_DIR: run,
      XDG_SESSION_TYPE: session,
    };
    const started: ElectronApplication[] = [];
    const ends: (() => Promise<unknown>)[] = [];
    await use({
      daemon: startDaemon,
      gives(next) {
        pass = next;
      },
      asks: () => asks,
      other(destination, computer) {
        writeFileSync(join(bin, `${destination}.json`), JSON.stringify(computer));
      },
      toldOthers: () => readFileSync(join(bin, "said"), "utf8"),
      home,
      data: join(home, "config", "Bazhen"),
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
        processes.set(app, app.process());
        const window = await app.firstWindow();
        if (page?.startsWith("http:") === true) await window.waitForURL(`${page}/`);
        return desktop(app, window);
      },
      alone() {
        const child = spawn(PROGRAM, ["-r", BESIDE_IT, APP], {
          env,
          stdio: ["pipe", "pipe", "inherit"],
        });
        const ended = once(child, "exit");
        ends.push(() => {
          child.stdin.end();
          return ended;
        });
        let said = "";
        child.stdout.setEncoding("utf8").on("data", (more: string) => {
          said += more;
        });
        return {
          downloads: () => said.split("\n").filter((line) => line !== ""),
          hide: () => void child.stdin.write("\n"),
        };
      },
      async neighbour() {
        const child = spawn(PROGRAM, [`--user-data-dir=${join(home, "neighbour")}`, NEIGHBOUR], {
          env,
          stdio: ["pipe", "pipe", "inherit"],
        });
        const ended = once(child, "exit");
        ends.push(() => {
          child.stdin.end();
          return ended;
        });
        let said = "";
        child.stdout.setEncoding("utf8").on("data", (more: string) => {
          said += more;
        });
        await expect.poll(() => said).toContain("ready");
        return () => void child.stdin.write("\n");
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
    for (const app of started) await quit(app);
    for (const end of ends) await end();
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
    pagePid: () => app.evaluate(({ webContents }) => webContents.fromId(1)?.getOSProcessId() ?? 0),
  };
}

/** The process of each app started: Playwright doesn't give it any more once the app has ended. */
const processes = new WeakMap<ElectronApplication, ChildProcess>();
/**
 * Quits the app, waits until it has ended and gives its exit code. Playwright's own `close` quits it
 * by the debugger, which may break into Node as it reads a socket. The app closes that socket, Node
 * throws as it reads on, and Electron's box for the error keeps the app open. So the app quits by
 * itself, as for a person.
 */
export async function quit(app: ElectronApplication): Promise<number | null> {
  const child = processes.get(app);
  if (child === undefined) throw new Error("the suite didn't start this app");
  if (child.exitCode === null && child.signalCode === null) {
    const ended = once(child, "exit");
    await app.evaluate(({ app: electronApp }) => void setTimeout(() => electronApp.quit()));
    await ended;
  }
  // Nothing is left to quit: Playwright only clears up what it had for it.
  await app.close();
  return child.exitCode;
}

/** Picks an item as the menu on a Mac does, which isn't there on the system the tests run on. */
export const pick = (app: ElectronApplication, what: string) =>
  app.evaluate(({ app: electronApp }, picked) => {
    const events: NodeJS.EventEmitter = electronApp;
    events.emit("bazhen-picked", picked);
  }, what);
/** Has the test press OK in the app's boxes, and gives what they said so far. */
export async function boxes(app: ElectronApplication) {
  await app.evaluate(({ dialog }) => {
    globalThis.went = [];
    dialog.showMessageBox = (_window: unknown, options?: { message: string; detail?: string }) => {
      globalThis.went.push(`${options?.message} ${options?.detail}`);
      return Promise.resolve({ response: 0, checkboxChecked: false });
    };
  });
  return () => app.evaluate(() => globalThis.went);
}

/** What the bar that finds words in a page is called, in the app and to whoever can't see it. */
export const BAR = "Find in this page";

interface BarAt {
  /** Which page of the app's it is. */
  id: number;
  place: Electron.Rectangle;
}
/**
 * Where the bar is in the window, wherever among its views; null while it is in none. It isn't looked
 * for among all pages of the app: a test asks main by a debugger, which can come in while Electron
 * makes a page, and one half made ends the app as it is asked for its title.
 */
export const barAt = ({ app }: Desktop) =>
  app.evaluate(({ BaseWindow, WebContentsView }, title) => {
    const within = (view: Electron.View, left: number, top: number): BarAt | null => {
      const { x, y, width, height } = view.getBounds();
      const at = { x: left + x, y: top + y, width, height };
      if (view instanceof WebContentsView && view.webContents.getTitle() === title) {
        return { id: view.webContents.id, place: at };
      }
      for (const child of view.children) {
        const found = within(child, at.x, at.y);
        if (found !== null) return found;
      }
      return null;
    };
    const window = BaseWindow.getAllWindows()[0];
    return window === undefined ? null : within(window.contentView, 0, 0);
  }, BAR);

/** Whether the window has the bar, seen or not. */
export const hasBar = async (running: Desktop) => (await barAt(running)) !== null;

/**
 * How much of what the bar has drawn is on the screen where the bar is, from 0 to 1. The screen is
 * asked, as a view that lies under another works all the same: it has the keyboard, it finds, and
 * Electron says that it is visible. On X11 alone, where any program may look at the screen.
 */
export async function barInSight(running: Desktop): Promise<number> {
  const at = await barAt(running);
  if (at === null) return 0;
  return running.app.evaluate(
    async ({ BaseWindow, desktopCapturer, screen, webContents }, { id, place }) => {
      const window = BaseWindow.getAllWindows()[0];
      const bar = webContents.fromId(id);
      if (window === undefined || bar === undefined) return 0;
      const { x, y } = window.getContentBounds();
      const [shown] = await desktopCapturer.getSources({
        types: ["screen"],
        thumbnailSize: screen.getPrimaryDisplay().size,
      });
      const drawn = (await bar.capturePage()).toBitmap();
      const seen = shown?.thumbnail.crop({ ...place, x: x + place.x, y: y + place.y }).toBitmap();
      if (seen === undefined || drawn.length === 0 || seen.length !== drawn.length) return 0;
      // Its ground, just within its edge. A page may have the same: only what is drawn on it tells.
      const ground = (28 * place.width + 11) * 4;
      const differs = (one: number, other: Buffer, from: number) =>
        [0, 1, 2].some(
          (side) => Math.abs((drawn[one + side] ?? 0) - (other[from + side] ?? 0)) > 24,
        );
      let [marks, there] = [0, 0];
      for (let one = 0; one < drawn.length; one += 4) {
        if (drawn[one + 3] !== 255 || !differs(one, drawn, ground)) continue;
        marks += 1;
        if (!differs(one, seen, one)) there += 1;
      }
      return marks === 0 ? 0 : there / marks;
    },
    at,
  );
}

/** Where a session's windows open, as the servers in playwright.config.ts said. */
function displayOf(session: DesktopOptions["session"]): Record<string, string> {
  const name = process.env[session === "x11" ? "BAZHEN_TEST_X11" : "BAZHEN_TEST_WAYLAND"];
  if (name === undefined) throw new Error(`no ${session} display was started`);
  if (session === "x11") return { DISPLAY: `:${name}` };
  // By its path, as the app's runtime folder is another.
  return { WAYLAND_DISPLAY: join(process.env["XDG_RUNTIME_DIR"] ?? "", name) };
}
