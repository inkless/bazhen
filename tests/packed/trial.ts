// What the trials of the packed desktop app share: the person they are, what runs on the computer, the
// app's pages, and the Bazhen that was set up. Loaded only on a host that exists to be thrown away.
import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  writeFileSync,
} from "node:fs";
import { homedir, tmpdir, userInfo } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

if (!existsSync("/etc/bazhen-disposable-host")) {
  console.error(
    "tests/packed installs the app and starts Bazhen, so it runs only on a host that exists to be thrown away. Never create /etc/bazhen-disposable-host on a machine you work on.",
  );
  process.exit(2);
}

export const isMac = process.platform === "darwin";
/**
 * The person's home. On Linux one of the trial's own, in /tmp, as a socket's path has little room. A Mac
 * starts an app with the home of whoever is logged in, so there it is that one.
 */
export const home = isMac ? homedir() : mkdtempSync("/tmp/bz-app.");
/** Where what Bazhen puts in a home is. */
const ITS = join(home, ".local/");
export const display = process.env["DISPLAY"] ?? "";
const user = userInfo().username;

// Where nothing listens: a release's version would ask GitHub for a newer one.
const HTTPS_PROXY = "http://127.0.0.1:9";

/** What a program started from the person's desktop has, and nothing of the caller's. */
export const DESKTOP: Readonly<Record<string, string>> = {
  HOME: home,
  HTTPS_PROXY,
  LOGNAME: user,
  USER: user,
  ...(isMac
    ? { PATH: "/usr/bin:/bin:/usr/sbin:/sbin", SHELL: "/bin/zsh", TMPDIR: tmpdir() }
    : {
        DISPLAY: display,
        LANG: "C.UTF-8",
        PATH: "/usr/local/bin:/usr/bin:/bin",
        SHELL: "/bin/bash",
        XDG_RUNTIME_DIR: join(home, "run"),
      }),
};

/** What a shell gives itself, the agent's as well as the one that starts an AppImage. */
const SHELLS = new Set(["PWD", "OLDPWD", "SHLVL", "_"]);

export const ok = (what: string) => console.log(`ok: ${what}`);
export function need(holds: boolean, what: string): asserts holds {
  if (!holds) throw new Error(what);
}

/** Gives what `look` finds, once it finds something. */
export async function until<T>(what: string, look: () => T | undefined, seconds = 60): Promise<T> {
  const end = Date.now() + seconds * 1000;
  for (;;) {
    const found = look();
    if (found !== undefined) return found;
    if (Date.now() > end) throw new Error(`Not within ${seconds} seconds: ${what}`);
    await sleep(200);
  }
}
export const once = (is: boolean): true | undefined => (is ? true : undefined);

/** What `read` gives; nothing of a process that ended meanwhile, or is another user's. */
export function orNone<T>(read: () => T, none: T): T {
  try {
    return read();
  } catch {
    return none;
  }
}

export interface Running {
  readonly pid: string;
  readonly parent: string;
  readonly exe: string;
  readonly args: readonly string[];
  readonly env: readonly string[];
}

export const inProc = (pid: string, file: string) =>
  orNone(() => readFileSync(`/proc/${pid}/${file}`, "utf8"), "");
export const leadsTo = (path: string) => orNone(() => readlinkSync(path), "");
const onLinux = (): Running[] =>
  readdirSync("/proc")
    .filter((pid) => /^\d+$/.test(pid))
    .map((pid) => ({
      pid,
      parent: /^PPid:\t(\d+)$/m.exec(inProc(pid, "status"))?.[1] ?? "",
      exe: leadsTo(`/proc/${pid}/exe`),
      // Chromium writes its own over, with spaces between them.
      args: inProc(pid, "cmdline").split(/[\0 ]/).filter(Boolean),
      env: inProc(pid, "environ").split("\0").filter(Boolean),
    }));

/** One line of a Mac's ps for each process, by its pid. */
const listed = (...what: string[]): Map<string, string> => {
  const { stdout } = spawnSync("ps", ["-axww", ...what], {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  const lines = stdout.split("\n").map((line) => /^ *(\d+) +(.*)$/.exec(line));
  return new Map(lines.map((line) => [line?.[1] ?? "", line?.[2] ?? ""]));
};
function onMac(): Running[] {
  const parents = listed("-o", "pid=,ppid=");
  const commands = listed("-o", "pid=,command=");
  // A Mac says it after the command, and of its own programs not at all.
  const whole = listed("-E", "-o", "pid=,command=");
  return [...listed("-o", "pid=,comm=")].map(([pid, exe]) => {
    const command = commands.get(pid) ?? "";
    const after = (whole.get(pid) ?? "").slice(command.length);
    return {
      pid,
      parent: parents.get(pid) ?? "",
      exe,
      args: command.split(" ").filter(Boolean),
      env: after.split(" ").filter((word) => /^\w+=/.test(word)),
    };
  });
}
export const all = isMac ? onMac : onLinux;

export function run(program: string, ...args: string[]): string {
  const { status, stdout, stderr, error } = spawnSync(program, args, {
    cwd: home,
    encoding: "utf8",
    env: { ...DESKTOP, DISPLAY: "", TERM: "xterm-256color" },
    maxBuffer: 64 * 1024 * 1024,
  });
  need(status === 0, `${program} ${args.join(" ")}: ${error?.message ?? stdout + stderr}`);
  return stdout;
}
/** The command as the set-up linked it. */
export const bazhen = (...args: string[]) => run(join(home, ".local/bin/bazhen"), ...args);

/** Bazhen's own programs, and what runs in its terminals. */
export function bazhens(): Running[] {
  const found = new Map<string, Running>();
  // A parent may come after its child, so once more for as long as there are new ones.
  for (let known = -1; known < found.size;) {
    known = found.size;
    for (const one of all()) {
      const isIts = one.exe.startsWith(ITS) || one.env.some((v) => v.startsWith("BAZHEN_"));
      if (isIts || found.has(one.parent)) found.set(one.pid, one);
    }
  }
  return [...found.values()];
}

/** The page that was asked gave way to another, or closed, before it answered. */
class PageGone extends Error {}
/** Chromium's words for that: the second is between two pages, where neither has run yet. */
const GONE = new Set([
  "Inspected target navigated or closed",
  "Cannot find default execution context",
]);

/** Asks Chromium's debugging port, which it opens for a switch of its own, for `method`. */
export async function ask(socket: WebSocket, method: string, params: object): Promise<unknown> {
  if (socket.readyState !== WebSocket.OPEN) throw new PageGone(`${method}: it was closed`);
  const id = Math.trunc(Math.random() * 1e9);
  const answer = new Promise<unknown>((done, failed) => {
    const hear = (event: MessageEvent) => {
      const said = JSON.parse(String(event.data));
      if (said.id !== id) return;
      socket.removeEventListener("message", hear);
      if (said.error === undefined) done(said.result);
      else {
        const { message } = said.error;
        failed(new (GONE.has(message) ? PageGone : Error)(`${method}: ${message}`));
      }
    };
    socket.addEventListener("message", hear);
    socket.addEventListener("close", () => failed(new PageGone(`${method}: it closed`)));
  });
  socket.send(JSON.stringify({ id, method, params }));
  return answer;
}

interface Page {
  readonly type: string;
  readonly url: string;
  readonly webSocketDebuggerUrl: string;
}
export const pages = async (port: string): Promise<Page[]> => {
  const got = await fetch(`http://127.0.0.1:${port}/json/list`);
  return JSON.parse(await got.text());
};

/** What those pages are, for a person to read: a page of the app's own is its whole text. */
const shown = async (port: string) =>
  (await pages(port)).map(({ type, url }) => `${type} ${url.slice(0, 60)}`).join(", ");

/** Clicks what `where` finds in the page at `address`, with the mouse. Gives whether it is there. */
async function pressIn(address: string, where: string): Promise<boolean> {
  const socket = new WebSocket(address);
  try {
    await new Promise<void>((done, failed) => {
      socket.addEventListener("open", () => done());
      socket.addEventListener("error", () => failed(new PageGone(`${address} isn't there`)));
    });
    const found = await ask(socket, "Runtime.evaluate", { expression: where, returnByValue: true });
    const [x, y] = JSON.parse(JSON.stringify(found)).result?.value ?? [];
    if (x === undefined) return false;
    const mouse = async (type: string) =>
      ask(socket, "Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
    await mouse("mousePressed");
    try {
      await mouse("mouseReleased");
    } catch (error) {
      // The click itself has the page give way. Never a second one: whoever asked sees what came of it.
      if (!(error instanceof PageGone)) throw error;
    }
    return true;
  } finally {
    socket.close();
  }
}

/**
 * Clicks the button for `asks` in whichever of the app's pages shows it. As the app starts, one page
 * soon follows another, so one that goes while it is looked at is no fault: the next is looked at.
 */
async function press(port: string, asks: string): Promise<void> {
  const where = `(() => {
    const shown = [...document.querySelectorAll('a[href^="bazhen-app:${asks}"]')]
      .map((a) => a.getBoundingClientRect()).find((box) => box.width > 0);
    return shown && [shown.x + shown.width / 2, shown.y + shown.height / 2];
  })()`;
  const end = Date.now() + 60_000;
  while (Date.now() < end) {
    for (const { type, webSocketDebuggerUrl } of await pages(port)) {
      if (type !== "page" && type !== "webview") continue;
      try {
        if (await pressIn(webSocketDebuggerUrl, where)) return;
      } catch (error) {
        if (!(error instanceof PageGone)) throw error;
      }
    }
    await sleep(200);
  }
  throw new Error(`No page shows ${asks}: ${await shown(port)}`);
}

/** Presses "Set up" in the app whose debugging port is `port`, and waits for Bazhen's page in it. */
export async function pressesSetUp(port: string): Promise<void> {
  await press(port, "set-up");
  const end = Date.now() + 90_000;
  while (!(await pages(port)).some(({ url }) => /^http:\/\/127\.0\.0\.1:\d+\//.test(url))) {
    need(Date.now() < end, `Bazhen's page isn't open: ${await shown(port)}`);
    await sleep(200);
  }
  ok("set up by its button, and Bazhen's page is open");
}

/** The debugging port that the app `said` it opened. */
export const portIn = (said: string) =>
  /^DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)\//m.exec(said)?.[1];

/** The names of the variables that `app` was started with and the desktop doesn't give. */
export function addedTo(app: Running | undefined): string[] {
  const names = (app?.env ?? []).map((line) => line.replace(/=.*/s, ""));
  const added = names.filter((name) => !(name in DESKTOP) && !SHELLS.has(name));
  console.log(
    `the app was started with, beside the desktop's own: ${added.join(" ") || "nothing"}`,
  );
  return added;
}

/** Opens a shell and gives its id, once it answers. */
export async function shell(): Promise<string> {
  const { terminalId } = JSON.parse(bazhen("shells", "open", "--json"));
  await answers(terminalId);
  return terminalId;
}
export async function answers(terminal: string): Promise<void> {
  await until(`the shell ${terminal}: ${bazhen("terminals", "screen", terminal)}`, () =>
    once(bazhen("terminals", "screen", terminal).includes("sum 42")),
  );
}

/** Sees that the Bazhen that was set up works, being `version`. Gives its shell. */
export async function works(version: string): Promise<string> {
  const said = bazhen("--version").trim();
  need(said === `bazhen ${version}`, `It is ${said}, and the file is of ${version}`);
  const opened = await shell();
  const doctor = bazhen("doctor");
  need(doctor.includes("\ninstalled by: Bazhen itself, in "), doctor);
  // No runner has Codex, and a trial's own home has no systemd to keep terminals apart.
  const warns = doctor
    .split("\n")
    .filter((line) => line.includes("warning:") && !/warning: (Codex |one terminal's )/.test(line));
  need(warns.length === 0, `doctor warns: ${warns.join("\n")}`);
  ok(`${said} by its link, a shell opens, and doctor finds nothing wrong`);
  return opened;
}

/** Electron gives its app some more, which /proc doesn't show. */
const isElectrons = (name: string) =>
  /^(ELECTRON_|CHROME_DESKTOP$|FC_FONTATIONS$|NO_AT_BRIDGE$|EGL_PLATFORM$)/.test(name);

/** Starts an agent and sees that it has nothing of the app's, whose own variables are `added`. */
export async function startsAnAgent(added: readonly string[]): Promise<void> {
  bazhen("agents", "launch", "claude-code", "--name", "tried");
  const written = join(home, "agent-env");
  await until("the agent's environment", () => once(existsSync(written)));
  const names = readFileSync(written, "utf8")
    .split("\n")
    .map((line) => line.replace(/=.*/, ""));
  need(names.includes("HOME"), "The agent wrote no environment");
  const left = names.filter((name) => added.includes(name) || isElectrons(name));
  const more = names.filter((name) => !(name in DESKTOP) && !SHELLS.has(name));
  console.log(`a new agent has, beside the desktop's own: ${more.filter(Boolean).join(" ")}`);
  need(left.length === 0, `The agent has of the app's variables: ${left.join(" ")}`);
  ok("a new agent has none of the app's variables");
  await until("the agent's report, by the hook", () =>
    once(/^tried .* {2}working/m.test(bazhen("agents", "list"))),
  );
}

export async function endsBazhen(shells: readonly string[]): Promise<void> {
  bazhen("agents", "close", "tried", "--confirm-busy");
  for (const id of shells) bazhen("shells", "close", id, "--confirm-busy");
  bazhen("stop");
  await until("Bazhen's end", () => once(bazhens().length === 0));
  ok("Bazhen stopped, with nothing left running");
}

/** Writes the login files of a person who has Claude Code, which here only says what it was given. */
export function moveIn(): void {
  mkdirSync(join(home, "run"), { mode: 0o700, recursive: true });
  mkdirSync(join(home, "bin"), { recursive: true });
  writeFileSync(
    join(home, "bin/claude"),
    `#!/bin/sh
case "\${1-}" in --version) echo "2.1.400 (Claude Code)"; exit 0 ;; esac
env > "$HOME/agent-env.new" && mv "$HOME/agent-env.new" "$HOME/agent-env"
session= prev=
for arg; do [ "$prev" = --session-id ] && session=$arg; prev=$arg; done
printf '{"session_id":"%s","prompt":"","prompt_id":"p-0"}' "$session" |
  "$HOME/.local/share/bazhen-versions/current/bazhen-hook" UserPromptSubmit
exec sleep 600
`,
  );
  chmodSync(join(home, "bin/claude"), 0o755);
  const login = `export HTTPS_PROXY=${HTTPS_PROXY}\nPATH="$HOME/bin:$HOME/.local/bin:$PATH"\nexport PATH\necho "sum $((40 + 2))"\n`;
  for (const file of [".bashrc", ".bash_profile", ".zshrc"]) writeFileSync(join(home, file), login);
}

export const versionIn = (file: string) => {
  const [, version] = /[-_](\d+\.\d+\.\d+.*?)[-_](?:x86_64|arm64|amd64)\./.exec(file) ?? [];
  need(version !== undefined, `${file} names no version`);
  return version;
};
