import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { execFileSync } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { ElectronApplication, Page } from "@playwright/test";
import {
  type Launcher,
  type StandIn,
  HOME_ID,
  VERSION,
  boxes,
  expect,
  pick,
  standIn,
  test as desktopTest,
} from "./desktop.ts";

const ABSENT = "Bazhen isn't running on this computer.";
const WARNED = "Bazhen runs, but your login shell gave no answer.";
const REFUSED = "Another Bazhen has this data folder: /home/ada/.local/share/bazhen.";
const V = "0.1.0";
const FILES = [
  "bazhen",
  "bazhen-daemon",
  "bazhen-holder",
  "bazhen-hook",
  "install.json",
  "licences.txt",
];

/**
 * What asks the login shell and puts Bazhen here in the stand-in's place: the real one, which
 * `make test-desktop` builds.
 */
const REAL = fileURLToPath(new URL("../../target/release/bazhen", import.meta.url));

/** What a start of the stand-in for `bazhen` comes to. */
interface Come {
  /** What it says for a person, at once. */
  readonly said?: string;
  /** What of its answer isn't as usual; null has it fail. */
  readonly answer?: object | null;
  /** It ends only as the test says. */
  readonly waits?: boolean;
}

/** `bazhen` on the test's computer, which starts nothing: the test runs what the app then finds. */
class Programs {
  readonly root: string;
  readonly command: string;
  readonly #desktop: Launcher;
  readonly #plan: string;
  /** The version that a set-up puts here: the real one's own. */
  readonly version = execFileSync(REAL, ["--version"], { encoding: "utf8" }).trim().split(" ")[1];

  constructor(desktop: Launcher) {
    this.#desktop = desktop;
    this.root = join(desktop.home, ".local/share/bazhen-versions");
    this.command = join(desktop.home, ".local/bin/bazhen");
    this.#plan = join(desktop.home, "plan");
    mkdirSync(this.#plan);
    writeFileSync(join(this.#plan, "ran"), "");
    writeFileSync(join(this.#plan, "ended"), "");
  }

  /** Has the starts to come go as `comes`, one after the other. */
  come(...comes: Come[]): void {
    for (const [at, { said = "", answer = {}, waits = false }] of comes.entries()) {
      const file = (name: string) => join(this.#plan, `${at + 1}.${name}`);
      const socket = join(this.#desktop.home, "run/bazhen/bazhen.sock");
      const told = { socket, page: "http://127.0.0.1:1", already: false, ...answer };
      writeFileSync(file("said"), said);
      writeFileSync(file("answer"), answer === null ? "" : `${JSON.stringify(told)}\n`);
      writeFileSync(file("code"), answer === null ? "1" : "0");
      if (!waits) this.go(at + 1);
    }
  }

  /** Has the start that is the `nth` end. */
  go(nth: number): void {
    writeFileSync(join(this.#plan, `${nth}.go`), "");
  }

  /** The starts so far, each as it was called. */
  readonly ran = () => this.#lines("ran");
  /** The starts that came to their end. */
  readonly ended = () => this.#lines("ended").length;

  #lines(name: string) {
    return readFileSync(join(this.#plan, name), "utf8").split("\n").slice(0, -1);
  }

  /** Has the person's login shell do `lines` as it starts. */
  logsIn(lines: string): void {
    for (const file of [".profile", ".bash_profile", ".zprofile"]) {
      writeFileSync(join(this.#desktop.home, file), `${lines}\n`);
    }
  }

  /** Puts a file in the person's home that can be run. */
  puts(path: string, script: string): void {
    const file = join(this.#desktop.home, path);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, script);
    chmodSync(file, 0o755);
  }

  /** The stand-in for `bazhen`, run by `interpreter`, which does the lines `first` before all else. */
  readonly script = (interpreter = "/bin/sh", first = "") => `#!${interpreter}
${first}[ "$1" = --version ] && { echo "bazhen ${V}"; exit 0; }
[ "$1" = find ] && exec "${REAL}" "$@"
[ "$1" = install ] && {
  "${this.#plan}/unpacked/bazhen" "$@" || exit
  cp "$0" "${this.root}/current/bazhen"
  exit
}
cd "${this.#plan}"
echo "$0 $*" >> ran
n=$(wc -l < ran)
[ -e "$n.code" ] || { echo "no test planned start $n" >&2; exit 1; }
cat "$n.said" >&2
while [ ! -e "$n.go" ]; do sleep 0.05; done
cat "$n.answer"
echo "$n" >> ended
exit "$(cat "$n.code")"
`;

  /** Puts an install in `folder`. */
  #put(folder: string) {
    mkdirSync(folder, { recursive: true });
    for (const name of FILES) {
      writeFileSync(join(folder, name), name);
      chmodSync(join(folder, name), 0o755);
    }
    writeFileSync(join(folder, "bazhen"), this.script());
  }

  /** Has the app have set Bazhen up here before. */
  installed(): void {
    this.#put(join(this.root, V));
    symlinkSync(V, join(this.root, "current"));
  }

  /**
   * Installs an app that brings programs along, and gives its program. Its `bazhen install` is the real
   * one's, which puts the folder it is in here, and then the stand-in in its own place.
   */
  carried(): string {
    const unpacked = join(this.#plan, "unpacked");
    this.#put(unpacked);
    copyFileSync(REAL, join(unpacked, "bazhen"));
    const app = join(this.#desktop.installer("install"), "bazhen-desktop");
    this.#put(join(app, "resources/bazhen"));
    return join(app, "bazhen-desktop");
  }
}

const servers: { close(): Promise<void> }[] = [];
const test = desktopTest.extend<{ programs: Programs; server: StandIn }>({
  programs: async ({ desktop }, use) => {
    await use(new Programs(desktop));
  },
  server: async ({ desktop }, use) => {
    const server = await standIn();
    await use(server);
    // It has the app's connections, which end with this.
    await desktop.stopDaemon();
    await server.close();
  },
});
test.afterEach(async () => {
  for (const server of servers.splice(0)) await server.close();
});

const says = (page: Page, name: string) =>
  expect(page.getByRole("heading", { name, exact: true })).toBeVisible({ timeout: 20_000 });
const press = (page: Page, name: string) => page.getByRole("link", { name, exact: true }).click();
const box = (page: Page) => page.getByRole("checkbox", { name: "Also as bazhen in the terminal" });

test("sets Bazhen up where there is none, with its command, and opens its page", async ({
  desktop,
  programs,
  server,
}) => {
  programs.come({ waits: true });
  const { page } = await desktop.launch(undefined, programs.carried());
  await says(page, "Set up Bazhen");
  await expect(box(page)).toBeChecked();
  expect([existsSync(programs.root), programs.ran()]).toEqual([false, []]);

  await press(page, "Set up");
  await says(page, "Starting Bazhen…");
  await desktop.daemon(server.origin);
  programs.go(1);
  await says(page, "Stand-in");
  const { root, version } = programs;
  expect(programs.ran()).toEqual([`${root}/${version}/bazhen start --login-env`]);
  expect(readdirSync(root).toSorted()).toEqual([".lock", version, "current"]);
  expect(readdirSync(join(root, String(version))).toSorted()).toEqual(FILES);
  expect(readlinkSync(programs.command)).toBe(`${programs.root}/current/bazhen`);
});

test("leaves the command out once its box is empty, by the keyboard too", async ({
  desktop,
  programs,
}) => {
  programs.come({ waits: true });
  const { page } = await desktop.launch(undefined, programs.carried());
  await says(page, "Set up Bazhen");
  await box(page).press("Space");
  await expect(box(page)).not.toBeChecked();
  await expect(page.getByRole("link")).toHaveCount(1);
  await page.getByRole("link", { name: "Set up", exact: true }).press("Enter");
  await says(page, "Starting Bazhen…");
  expect([existsSync(programs.root), existsSync(programs.command)]).toEqual([true, false]);
  programs.go(1);
});

test("says why it couldn't be set up, and does so once that is mended", async ({
  desktop,
  programs,
  server,
}) => {
  programs.come({ waits: true });
  const program = programs.carried();
  // A file where a folder has to be: a folder that may not be written stops no one who is root.
  mkdirSync(join(desktop.home, ".local"));
  writeFileSync(join(desktop.home, ".local/share"), "");
  const { page } = await desktop.launch(undefined, program);
  await press(page, "Set up");
  await says(page, "Bazhen couldn't be set up.");
  await expect(page.getByRole("group", { name: "What it said" })).toContainText(
    ".local/share/bazhen-versions can't be written: a file is where a folder has to be.",
  );
  await expect(box(page)).toBeChecked();
  expect(programs.ran()).toEqual([]);

  rmSync(join(desktop.home, ".local/share"));
  await press(page, "Try again");
  await says(page, "Starting Bazhen…");
  await desktop.daemon(server.origin);
  programs.go(1);
  await says(page, "Stand-in");
  expect(existsSync(programs.command)).toBe(true);
});

test("starts its own install as it is opened, and opens what runs then", async ({
  desktop,
  programs,
  server,
}) => {
  programs.installed();
  programs.come({ waits: true });
  const { page } = await desktop.launch();
  await says(page, "Starting Bazhen…");
  await expect(page.getByText("Your login shell is asked")).toBeVisible();
  await expect.poll(programs.ran).toEqual([`${programs.root}/${V}/bazhen start --login-env`]);
  await desktop.daemon(server.origin);
  programs.go(1);
  await says(page, "Stand-in");
  expect(await page.evaluate(() => history.length)).toBe(1);
});

test("goes by the socket that the start names", async ({ desktop, programs, server }) => {
  const elsewhere = join(desktop.home, "elsewhere.sock");
  const daemon = createServer((asked, answer) => {
    const health = { protocolId: "a", v: VERSION, page: server.origin, daemonId: HOME_ID };
    answer.writeHead(asked.url === "/v1/health" ? 200 : 404).end(JSON.stringify(health));
  });
  await new Promise<void>((resolve) => void daemon.listen(elsewhere, resolve));
  servers.push({
    async close() {
      daemon.closeAllConnections();
      await new Promise((resolve) => daemon.close(resolve));
    },
  });
  programs.installed();
  programs.come({ answer: { socket: elsewhere } });
  const { page } = await desktop.launch();
  await says(page, "Stand-in");
});

test("opens the Bazhen that runs, and starts none", async ({ desktop, programs, server }) => {
  programs.installed();
  const { page } = await desktop.launch(server.origin);
  await says(page, "Stand-in");
  await page.waitForTimeout(3_000);
  expect(programs.ran()).toEqual([]);
});

test("starts none by itself once it is open, and one as the person presses for it", async ({
  desktop,
  programs,
  server,
}) => {
  programs.installed();
  programs.come({});
  const { page } = await desktop.launch(server.origin);
  await says(page, "Stand-in");
  await desktop.stopDaemon();
  await says(page, ABSENT);
  // Time for the app to look twice more.
  await page.waitForTimeout(5_000);
  expect(programs.ran()).toEqual([]);

  await desktop.daemon(server.origin);
  await desktop.stopDaemon();
  await press(page, "Start Bazhen");
  await expect.poll(programs.ran).toHaveLength(1);
  await desktop.daemon(server.origin);
  await says(page, "Stand-in");
});

test("tries once more where another start came first, and opens the Bazhen that runs", async ({
  desktop,
  programs,
  server,
}) => {
  programs.installed();
  programs.come({ said: REFUSED, answer: null }, { answer: { already: true }, waits: true });
  const { page } = await desktop.launch();
  await expect(page.getByText("Trying once more…")).toBeVisible();
  await expect(page.getByText(REFUSED)).toBeVisible();
  await desktop.daemon(server.origin);
  programs.go(2);
  await says(page, "Stand-in");
  expect(programs.ran()).toHaveLength(2);
});

test("says why it didn't start, word for word, and tries again as the person presses", async ({
  desktop,
  programs,
  server,
}) => {
  const last = "BAZHEN_HOME must be an absolute path, not <b>rel</b>";
  programs.installed();
  programs.come({ said: "the first", answer: null }, { said: last, answer: null }, { waits: true });
  const { page } = await desktop.launch();
  await says(page, "Bazhen didn't start.");
  await expect(page.getByRole("group", { name: "What it said" })).toHaveText(last);
  // It is no opening, so it stays at that.
  await page.waitForTimeout(3_000);
  expect(programs.ran()).toHaveLength(2);

  await press(page, "Try again");
  await says(page, "Starting Bazhen…");
  await desktop.daemon(server.origin);
  programs.go(3);
  await says(page, "Stand-in");
});

test("sets its own install up again where that is damaged, and opens its page", async ({
  desktop,
  programs,
  server,
}) => {
  programs.installed();
  // An empty program ends without a word, and the app then holds each file against what was put there.
  writeFileSync(join(programs.root, V, "bazhen"), "");
  programs.come({ waits: true });
  const { page } = await desktop.launch(undefined, programs.carried());
  await says(page, "Bazhen on this computer is damaged.");
  await press(page, "Set up again");
  await says(page, "Starting Bazhen…");
  await desktop.daemon(server.origin);
  programs.go(1);
  await says(page, "Stand-in");
  const { root, version } = programs;
  expect(programs.ran()).toEqual([`${root}/${version}/bazhen start --login-env`]);
});

test("opens a Bazhen that answers after its start was given up", async ({
  desktop,
  programs,
  server,
}) => {
  const late = { said: "bazhen did not start within 120 s", answer: null };
  programs.installed();
  programs.come(late, late);
  const { page } = await desktop.launch();
  await says(page, "Bazhen didn't start.");
  await desktop.daemon(server.origin);
  await says(page, "Stand-in");
});

test("tells what the login shell's silence means before it opens Bazhen", async ({
  desktop,
  programs,
  server,
}) => {
  const warning = "warning: your login shell (/bin/bash) gave no environment";
  programs.installed();
  programs.come({ said: warning, answer: { failed: "it didn't answer within 10 s" } });
  const { page } = await desktop.launch();
  await says(page, WARNED);
  await desktop.daemon(server.origin);
  await expect(page.getByRole("group", { name: "What it said" })).toHaveText(warning);
  // It is there to be read, though Bazhen answers.
  await page.waitForTimeout(5_000);
  await press(page, "Open Bazhen");
  await says(page, "Stand-in");
});

test("shows what is to be read again where its process ends", async ({
  desktop,
  programs,
  server,
}) => {
  programs.installed();
  programs.come({ said: "warning: no answer", answer: { failed: "none" } });
  const { app, page } = await desktop.launch();
  await says(page, WARNED);
  await desktop.daemon(server.origin);
  await app.evaluate(({ webContents }) => {
    globalThis.ended = 0;
    const shown = webContents.fromId(1);
    shown?.on("render-process-gone", () => {
      globalThis.ended += 1;
    });
    // Chromium's own page for this: the process exits.
    shown?.loadURL("chrome://kill").catch(() => undefined);
  });
  await expect.poll(() => app.evaluate(() => globalThis.ended)).toBe(1);
  const heading = () => inPage(app, `document.querySelector("h1")?.textContent`).catch(() => "");
  await expect.poll(heading, { timeout: 20_000 }).toBe(WARNED);
  await inPage(app, `document.querySelector("a").click()`);
  await expect.poll(heading, { timeout: 20_000 }).toBe("Stand-in");
});

test("leaves a start alone as it is quit", async ({ desktop, programs }) => {
  programs.installed();
  programs.come({ said: "still at it", waits: true });
  const { app } = await desktop.launch();
  await expect.poll(programs.ran).toHaveLength(1);
  // Not `close`, which also waits for whoever has the app's files, as this start does.
  const gone = once(app.process(), "exit");
  await app.evaluate(({ app: electronApp }) => {
    setTimeout(() => electronApp.quit(), 0);
  });
  await gone;
  expect(programs.ended()).toBe(0);
  programs.go(1);
  await expect.poll(programs.ended).toBe(1);
});

/** Has Homebrew put a Bazhen on the person's PATH, by a link as it does. */
function brews(programs: Programs, home: string): string {
  programs.puts("Cellar/bazhen/bin/bazhen", programs.script());
  mkdirSync(join(home, "brew/bin"), { recursive: true });
  const link = join(home, "brew/bin/bazhen");
  symlinkSync("../../Cellar/bazhen/bin/bazhen", link);
  programs.logsIn(`export PATH="${home}/brew/bin:$PATH"`);
  return link;
}

test("starts the Bazhen that Homebrew put here, and sets none up", async ({
  desktop,
  programs,
  server,
}) => {
  const brewed = brews(programs, desktop.home);
  programs.come({ waits: true }, {});
  const { page } = await desktop.launch(undefined, programs.carried());
  await says(page, "Starting Bazhen…");
  await desktop.daemon(server.origin);
  programs.go(1);
  await says(page, "Stand-in");

  await desktop.stopDaemon();
  await press(page, "Start Bazhen");
  await expect.poll(programs.ran).toEqual(Array(2).fill(`${brewed} start --login-env`));
  expect(existsSync(programs.root)).toBe(false);
});

test("starts one by the name it is found by, with the PATH of the person's terminals", async ({
  desktop,
  programs,
}) => {
  // As npm's, which needs a node that the app's own PATH lacks; and as a version manager's link, whose
  // program goes by the name it was called by.
  programs.puts("node/its-node", '#!/bin/sh\nexec /bin/sh "$@"\n');
  const goesByItsName = '[ "${0##*/}" = bazhen ] || exit 1\n';
  programs.puts("node/shim", programs.script("/usr/bin/env its-node", goesByItsName));
  symlinkSync("shim", join(desktop.home, "node/bazhen"));
  programs.logsIn(`export PATH="${desktop.home}/node:$PATH"`);
  programs.come({ waits: true });
  await desktop.launch(undefined, programs.carried());
  await expect.poll(programs.ran).toEqual([`${desktop.home}/node/bazhen start --login-env`]);
  programs.go(1);
});

test("offers to set Bazhen up where the login shell hangs, and says that one may be there", async ({
  desktop,
  programs,
}) => {
  brews(programs, desktop.home);
  programs.logsIn("sleep 60");
  const { page } = await desktop.launch(undefined, programs.carried());
  await says(page, "Looking for Bazhen…");
  await says(page, "Set up Bazhen");
  await expect(page.getByText("so there may be a Bazhen this app can't see.")).toBeVisible();
  expect(programs.ran()).toEqual([]);
});

test("asks no login shell where Bazhen runs, or where the app has its own install", async ({
  desktop,
  programs,
  server,
}) => {
  const asked = join(desktop.home, "asked");
  programs.logsIn(`: > "${asked}"`);
  programs.come({});
  const program = programs.carried();
  const { app, page } = await desktop.launch(server.origin, program);
  await says(page, "Stand-in");
  await app.close();
  await desktop.stopDaemon();
  programs.installed();
  await desktop.launch(undefined, program);
  await expect.poll(programs.ended).toBe(1);
  expect(existsSync(asked)).toBe(false);
});

test("opens a Bazhen that comes up while the login shell is asked, and starts none", async ({
  desktop,
  programs,
  server,
}) => {
  brews(programs, desktop.home);
  const go = join(desktop.home, "go");
  const path = `export PATH="${desktop.home}/brew/bin:$PATH"`;
  programs.logsIn(`while [ ! -e "${go}" ]; do sleep 0.05; done\n${path}`);
  const { page } = await desktop.launch(undefined, programs.carried());
  await says(page, "Looking for Bazhen…");
  await desktop.daemon(server.origin);
  await says(page, "Stand-in");
  writeFileSync(go, "");
  await page.waitForTimeout(2_000);
  expect(programs.ran()).toEqual([]);
});

test("offers nothing where it brings no programs, and asks no login shell", async ({
  desktop,
  programs,
}) => {
  const asked = join(desktop.home, "asked");
  programs.logsIn(`: > "${asked}"`);
  const { page } = await desktop.launch();
  await says(page, ABSENT);
  await expect(page.getByText("bazhen start", { exact: true })).toBeVisible();
  await expect(page.getByRole("link")).toHaveCount(0);
  await page.waitForTimeout(3_000);
  expect([existsSync(asked), programs.ran()]).toEqual([false, []]);
});

test("has the menu say what is so, and its Reload Page start none", async ({
  desktop,
  programs,
  server,
}) => {
  programs.installed();
  const { app, page } = await desktop.launch(server.origin);
  await says(page, "Stand-in");
  await desktop.stopDaemon();
  await says(page, ABSENT);
  const said = await boxes(app);
  await pick(app, "config.reload");
  await expect.poll(said).toEqual([`${ABSENT} config.toml wasn't reloaded.`]);
  await pick(app, "page.reload");
  await page.waitForTimeout(3_000);
  await says(page, ABSENT);
  expect(programs.ran()).toEqual([]);
});

/** What a page that asks for `url` is given; `link` is a page whose link asks for it by itself. */
interface Asked {
  readonly url: string;
  readonly link: string;
  /** What on the page's own server sends whoever asks it on to `url`. */
  readonly sender: string;
}
/** Each way for a page to ask, which runs in it. */
const WAYS: Readonly<Record<string, (asked: Asked) => void>> = {
  "a link": ({ link }) => {
    document.body.insertAdjacentHTML("beforeend", link);
    document.querySelector<HTMLAnchorElement>("a:last-of-type")?.click();
  },
  "a window": ({ url }) => void open(url),
  "its address": ({ url }) => location.assign(url),
  "a redirect": ({ sender }) => location.assign(sender),
  "a form": ({ url }) => {
    document.body.insertAdjacentHTML("beforeend", `<form action="${url}"></form>`);
    document.querySelector("form")?.submit();
  },
  "a form that posts": ({ url }) => {
    document.body.insertAdjacentHTML("beforeend", `<form method="post" action="${url}"></form>`);
    document.querySelector("form")?.submit();
  },
  "a frame": ({ url }) => {
    document.body.insertAdjacentHTML("beforeend", `<iframe src="${url}"></iframe>`);
  },
  "a link in a frame, for the whole window": ({ link }) => {
    const frame = document.createElement("iframe");
    frame.srcdoc = `${link}<script>document.links[0].click()</script>`;
    document.body.append(frame);
  },
  "a frame made as the app's own page": ({ link }) => {
    const frame = document.createElement("iframe");
    const html = `${link}<script>document.links[0].click()</script>`;
    frame.src = `data:text/html;charset=utf-8,${encodeURIComponent(html)}`;
    document.body.append(frame);
  },
  "a page made as the app's own": ({ link }) => {
    const html = `${link}<script>document.links[0].click()</script>`;
    location.assign(`data:text/html;charset=utf-8,${encodeURIComponent(html)}`);
  },
};

/**
 * Runs `script` in the window's page, and gives what it comes to. Through the app: Playwright waits
 * for a navigation that the app stopped to finish, and looks at nothing meanwhile.
 */
const inPage = (app: ElectronApplication, script: string): Promise<unknown> =>
  app.evaluate(({ webContents }, run) => webContents.fromId(1)?.executeJavaScript(run), script);

for (const [way, ask] of Object.entries(WAYS)) {
  test(`takes none of what it offers from Bazhen's page, by ${way}`, async ({
    desktop,
    programs,
    server,
  }) => {
    programs.come({});
    const { app, page } = await desktop.launch(undefined, programs.carried());
    const heading = () => inPage(app, `document.querySelector("h1")?.textContent`);
    // The app offered it a moment ago.
    await says(page, "Set up Bazhen");
    await desktop.daemon(server.origin);
    // First what was offered last: once a redirect was stopped, the app has offered something else.
    for (const what of ["set-up", "set-up-linked", "start", "open"]) {
      const url = `bazhen-app:${what}`;
      const link = `<a href="${url}" target="_top">press</a>`;
      const asked: Asked = { url, link, sender: `/to/${encodeURIComponent(url)}` };
      await expect.poll(heading, { timeout: 20_000 }).toBe("Stand-in");
      await inPage(app, `(${ask.toString()})(${JSON.stringify(asked)}); null`);
      await page.waitForTimeout(500);
      // Some of them take the page away, and the app opens it again.
    }
    await expect.poll(heading, { timeout: 20_000 }).toBe("Stand-in");
    expect([programs.ran(), existsSync(programs.root)]).toEqual([[], false]);
  });
}
