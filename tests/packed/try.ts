// Tries the desktop app as the file people download, as a person does who has nothing of Bazhen yet:
//
//   node tests/packed/try.ts image <.AppImage>    set up, used, quit
//   node tests/packed/try.ts deb <.deb>           installed, set up, used, removed
//   node tests/packed/try.ts refused <.AppImage>  where the system refuses Chromium's sandbox
//
// It needs a display with a window manager, wmctrl, and sudo without a password. What it starts it ends
// as a person would, by closing the window or by Bazhen's own commands: it sends no signal.
import { type ChildProcess, execFileSync, spawn, spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { userInfo } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

if (!existsSync("/etc/bazhen-disposable-host")) {
  console.error(
    "tests/packed/try.ts installs the app and starts Bazhen, so it runs only on a host that exists to be thrown away. Never create /etc/bazhen-disposable-host on a machine you work on.",
  );
  process.exit(2);
}

const ENTRY = "/usr/share/applications/io.github.bazhen.app.desktop";
/** The package's own profile, and the one docs/desktop-app.md has people write for a build of theirs. */
const PROFILE = "/etc/apparmor.d/io.github.bazhen.app";
const THEIRS = "/etc/apparmor.d/bazhen-desktop";

/** In /tmp, as a socket's path has little room. */
const home = mkdtempSync("/tmp/bz-app.");
const display = process.env["DISPLAY"] ?? "";
const user = userInfo().username;

/** What a program started from the person's desktop has, and nothing of the caller's. */
const DESKTOP: Readonly<Record<string, string>> = {
  DISPLAY: display,
  HOME: home,
  LANG: "C.UTF-8",
  LOGNAME: user,
  PATH: "/usr/local/bin:/usr/bin:/bin",
  SHELL: "/bin/bash",
  USER: user,
  XDG_RUNTIME_DIR: join(home, "run"),
};

/** What a shell gives itself, the agent's as well as the one that starts an AppImage. */
const SHELLS = new Set(["PWD", "OLDPWD", "SHLVL", "_"]);

const ok = (what: string) => console.log(`ok: ${what}`);
function need(holds: boolean, what: string): asserts holds {
  if (!holds) throw new Error(what);
}

/** Gives what `look` finds, once it finds something. */
async function until<T>(what: string, look: () => T | undefined, seconds = 60): Promise<T> {
  const end = Date.now() + seconds * 1000;
  for (;;) {
    const found = look();
    if (found !== undefined) return found;
    if (Date.now() > end) throw new Error(`Not within ${seconds} seconds: ${what}`);
    await sleep(200);
  }
}
const once = (is: boolean): true | undefined => (is ? true : undefined);

/** What `read` gives; nothing of a process that ended meanwhile, or is another user's. */
function orNone<T>(read: () => T, none: T): T {
  try {
    return read();
  } catch {
    return none;
  }
}

interface Running {
  readonly pid: string;
  readonly exe: string;
  readonly args: readonly string[];
  readonly env: readonly string[];
}
const inProc = (pid: string, file: string) =>
  orNone(() => readFileSync(`/proc/${pid}/${file}`, "utf8"), "");
const leadsTo = (path: string) => orNone(() => readlinkSync(path), "");
/** The AppArmor profile a process is in, with its mode. */
const profileOf = ({ pid }: Running) => inProc(pid, "attr/current").trim();
/** The user namespace a process is in; nothing where it may not be read. */
const usersOf = (pid: string) => leadsTo(`/proc/${pid}/ns/user`);
const all = (): Running[] =>
  readdirSync("/proc")
    .filter((pid) => /^\d+$/.test(pid))
    .map((pid) => ({
      pid,
      exe: leadsTo(`/proc/${pid}/exe`),
      // Chromium writes its own over, with spaces between them.
      args: inProc(pid, "cmdline").split(/[\0 ]/).filter(Boolean),
      env: inProc(pid, "environ").split("\0").filter(Boolean),
    }));
const theApps = () => all().filter(({ exe }) => /\/bazhen-desktop( \(deleted\))?$/.test(exe));
/** Bazhen's own programs, and what runs in its terminals. */
const bazhens = () =>
  all().filter(
    ({ exe, env }) => exe.startsWith(`${home}/`) || env.some((v) => v.startsWith("BAZHEN_")),
  );
const mounts = () =>
  readFileSync("/proc/self/mounts", "utf8")
    .split("\n")
    .map((line) => line.split(" ")[1] ?? "")
    .filter((path) => path.includes("/.mount_"));

const windows = () =>
  spawnSync("wmctrl", ["-l"], { encoding: "utf8" }).stdout.split("\n").filter(Boolean);

function run(program: string, ...args: string[]): string {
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
const bazhen = (...args: string[]) => run(join(home, ".local/bin/bazhen"), ...args);

const UNSAFE = "no-sandbox";

/** The app, started from the desktop by `command`. */
class App {
  readonly #child: ChildProcess;
  readonly #log: string;

  constructor(command: readonly string[], ...more: string[]) {
    const [program = "", ...args] = command;
    this.#log = join(home, `app-${Date.now()}.log`);
    const log = openSync(this.#log, "w");
    this.#child = spawn(program, [...args, ...more], {
      cwd: home,
      env: DESKTOP,
      stdio: ["ignore", log, log],
    });
  }

  get said(): string {
    return readFileSync(this.#log, "utf8");
  }

  get ended(): number | string | undefined {
    return this.#child.exitCode ?? this.#child.signalCode ?? undefined;
  }

  /** The first of its processes, once its window is there. */
  async opens(): Promise<Running> {
    await until(`its window. ${this.said}`, () => {
      need(this.ended === undefined, `It ended with ${this.ended}: ${this.said}`);
      return once(windows().length > 0);
    });
    const [main, ...others] = theApps().filter(({ args }) => !args.join(" ").includes("--type="));
    need(main !== undefined && others.length === 0, `${others.length + 1} apps run`);
    return main;
  }

  /** Sees that no process of it goes without Chromium's sandbox. */
  async isSandboxed(main: Running): Promise<void> {
    const page = await until("the page's process", () =>
      theApps().find(({ args }) => args.includes("--type=renderer")),
    );
    for (const { args } of theApps()) {
      need(!args.join(" ").includes(UNSAFE), `It runs as ${args.join(" ")}`);
    }
    const status = await until("the page's seccomp filter", () => {
      const now = inProc(page.pid, "status");
      return /^Seccomp:\t2$/m.test(now) ? now : undefined;
    });
    need(/^NoNewPrivs:\t1$/m.test(status), "Its page may gain rights");
    const own = usersOf(page.pid);
    need(own === "" || own !== usersOf(main.pid), "Its page is in the app's own namespace");
    ok("each process has Chromium's sandbox, and no command line gives it up");
  }

  /** Closes its window, and sees it end with all that is its. */
  async quits(): Promise<void> {
    const [window = ""] = windows();
    run("env", `DISPLAY=${display}`, "wmctrl", "-i", "-c", window.split(" ")[0] ?? "");
    const code = await until("the app's end, after its window was closed", () => this.ended);
    need(code === 0, `It ended with ${code}: ${this.said}`);
    await until("the end of all its processes", () => once(theApps().length === 0));
    await until(`the end of its mount, ${mounts().join()}`, () => once(mounts().length === 0));
    ok("quit, with no process and no mount left");
  }
}

/** Asks Chromium's debugging port, which it opens for a switch of its own, for `method`. */
async function ask(socket: WebSocket, method: string, params: object): Promise<unknown> {
  const id = Math.trunc(Math.random() * 1e9);
  const answer = new Promise<unknown>((done, failed) => {
    const hear = (event: MessageEvent) => {
      const said = JSON.parse(String(event.data));
      if (said.id !== id) return;
      socket.removeEventListener("message", hear);
      if (said.error === undefined) done(said.result);
      else failed(new Error(`${method}: ${said.error.message}`));
    };
    socket.addEventListener("message", hear);
  });
  socket.send(JSON.stringify({ id, method, params }));
  return answer;
}

interface Page {
  readonly type: string;
  readonly url: string;
  readonly webSocketDebuggerUrl: string;
}
const pages = async (port: string): Promise<Page[]> => {
  const got = await fetch(`http://127.0.0.1:${port}/json/list`);
  return JSON.parse(await got.text());
};

/** What those pages are, for a person to read: a page of the app's own is its whole text. */
const shown = async (port: string) =>
  (await pages(port)).map(({ type, url }) => `${type} ${url.slice(0, 60)}`).join(", ");

/** Clicks the button for `asks` in whichever of the app's pages shows it, with the mouse. */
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
      const socket = new WebSocket(webSocketDebuggerUrl);
      try {
        await new Promise((done, failed) => {
          socket.addEventListener("open", done);
          socket.addEventListener("error", failed);
        });
        const found = await ask(socket, "Runtime.evaluate", {
          expression: where,
          returnByValue: true,
        });
        const [x, y] = JSON.parse(JSON.stringify(found)).result?.value ?? [];
        if (x === undefined) continue;
        for (const event of ["mousePressed", "mouseReleased"]) {
          await ask(socket, "Input.dispatchMouseEvent", {
            type: event,
            x,
            y,
            button: "left",
            clickCount: 1,
          });
        }
        return;
      } finally {
        socket.close();
      }
    }
    await sleep(200);
  }
  throw new Error(`No page shows ${asks}: ${await shown(port)}`);
}

/** Opens the app as the desktop does, then again to press "Set up", and gives it, set up. */
async function setsUp(command: readonly string[]): Promise<{ app: App; added: string[] }> {
  const first = new App(command);
  const main = await first.opens();
  await first.isSandboxed(main);
  await first.quits();

  const app = new App(command, "--remote-debugging-port=0");
  await app.opens();
  const port = await until(
    "the debugging port",
    () => /^DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)\//m.exec(app.said)?.[1],
  );
  await press(port, "set-up");
  const end = Date.now() + 90_000;
  while (!(await pages(port)).some(({ url }) => /^http:\/\/127\.0\.0\.1:\d+\//.test(url))) {
    need(Date.now() < end, `Bazhen's page isn't open: ${await shown(port)}`);
    await sleep(200);
  }
  ok("set up by its button, and Bazhen's page is open");
  const [again] = theApps().filter(({ args }) => !args.join(" ").includes("--type="));
  const names = (again?.env ?? []).map((line) => line.replace(/=.*/s, ""));
  const added = names.filter((name) => !(name in DESKTOP) && !SHELLS.has(name));
  console.log(
    `the app was started with, beside the desktop's own: ${added.join(" ") || "nothing"}`,
  );
  return { app, added };
}

/** Opens a shell and gives its id, once it answers. */
async function shell(): Promise<string> {
  const { terminalId } = JSON.parse(bazhen("shells", "open", "--json"));
  await answers(terminalId);
  return terminalId;
}
async function answers(terminal: string): Promise<void> {
  await until(`the shell ${terminal}: ${bazhen("terminals", "screen", terminal)}`, () =>
    once(bazhen("terminals", "screen", terminal).includes("sum 42")),
  );
}

/** Sees that the Bazhen that was set up works, being `version`. Gives its shell. */
async function works(version: string): Promise<string> {
  const said = bazhen("--version").trim();
  need(said === `bazhen ${version}`, `It is ${said}, and the file is of ${version}`);
  const opened = await shell();
  const doctor = bazhen("doctor");
  need(doctor.includes("\ninstalled by: the desktop app, in "), doctor);
  // No runner has Codex, and a trial's own home has no systemd to keep terminals apart.
  const warns = doctor
    .split("\n")
    .filter((line) => line.includes("warning:") && !/warning: (Codex |one terminal's )/.test(line));
  need(warns.length === 0, `doctor warns: ${warns.join("\n")}`);
  ok(`${said} by its link, a shell opens, and doctor finds nothing wrong`);
  return opened;
}

/** Sees that nothing of Bazhen's lies in the app's own folder `at`, which goes or may go. */
function liesOutside(at: string): void {
  const programs = bazhens();
  need(programs.length > 1, "Bazhen doesn't run");
  for (const { pid, exe, env } of programs) {
    const open = orNone(() => readdirSync(`/proc/${pid}/fd`), []);
    const its = [
      exe,
      leadsTo(`/proc/${pid}/cwd`),
      ...open.map((fd) => leadsTo(`/proc/${pid}/fd/${fd}`)),
      ...env,
      ...inProc(pid, "maps").split("\n"),
    ];
    const inApp = its.filter((one) => one.includes(at));
    need(inApp.length === 0, `${exe} has of the app's: ${inApp.join("\n")}`);
  }
  ok(`nothing of Bazhen's lies in ${at}: no program, folder, open file or variable`);
}

/** Electron gives its app some more, which /proc doesn't show. */
const isElectrons = (name: string) =>
  /^(ELECTRON_|CHROME_DESKTOP$|FC_FONTATIONS$|NO_AT_BRIDGE$|EGL_PLATFORM$)/.test(name);

/** Starts an agent and sees that it has nothing of the app's, whose own variables are `added`. */
async function startsAnAgent(added: readonly string[]): Promise<void> {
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
}

async function endsBazhen(shells: readonly string[]): Promise<void> {
  bazhen("agents", "close", "tried", "--confirm-busy");
  for (const id of shells) bazhen("shells", "close", id, "--confirm-busy");
  bazhen("stop");
  await until("Bazhen's end", () => once(bazhens().length === 0));
  ok("Bazhen stopped, with nothing left running");
}

/** Writes the login files of a person who has Claude Code, which here only says what it was given. */
function moveIn(): void {
  mkdirSync(join(home, "run"), { mode: 0o700 });
  mkdirSync(join(home, "bin"));
  writeFileSync(
    join(home, "bin/claude"),
    `#!/bin/sh
case "\${1-}" in --version) echo "2.1.400 (Claude Code)"; exit 0 ;; esac
env > "$HOME/agent-env.new" && mv "$HOME/agent-env.new" "$HOME/agent-env"
exec sleep 600
`,
  );
  chmodSync(join(home, "bin/claude"), 0o755);
  const login = `PATH="$HOME/bin:$HOME/.local/bin:$PATH"\nexport PATH\necho "sum $((40 + 2))"\n`;
  for (const file of [".bashrc", ".bash_profile"]) writeFileSync(join(home, file), login);
}

const versionIn = (file: string) => {
  const [, version] = /[-_](\d+\.\d+\.\d+.*?)[-_](?:x86_64|arm64|amd64)\./.exec(file) ?? [];
  need(version !== undefined, `${file} names no version`);
  return version;
};

async function image(file: string): Promise<void> {
  const { app, added } = await setsUp([file]);
  const [mount] = mounts();
  need(mount !== undefined, "The AppImage has no mount");
  const opened = await works(versionIn(file));
  liesOutside(mount);
  await app.quits();
  await answers(opened);
  const second = await shell();
  await startsAnAgent(added);
  liesOutside(mount);
  await endsBazhen([opened, second]);
}

const sudo = (...args: string[]) =>
  execFileSync("sudo", args, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });

async function deb(file: string): Promise<void> {
  const theirs = "# A profile of the person's own.\n";
  execFileSync("sudo", ["tee", THEIRS], { input: theirs, stdio: ["pipe", "ignore", "inherit"] });
  sudo("env", "DEBIAN_FRONTEND=noninteractive", "apt-get", "install", "-y", file);
  const line = /^Exec=(.*) %U$/m.exec(readFileSync(ENTRY, "utf8"))?.[1];
  need(line !== undefined, `${ENTRY} starts nothing`);
  const helper = statSync("/opt/Bazhen/chrome-sandbox");
  need((helper.mode & 0o7777) === 0o755 && helper.uid === 0, "chrome-sandbox lends root's rights");
  const restricts = orNone(
    () => readFileSync("/proc/sys/kernel/apparmor_restrict_unprivileged_userns", "utf8").trim(),
    "0",
  );
  need(restricts !== "1" || existsSync(PROFILE), `${PROFILE} isn't there`);
  ok(`installed; its AppArmor profile is ${existsSync(PROFILE) ? "in place" : "not needed here"}`);

  const { app, added } = await setsUp([line]);
  const opened = await works(versionIn(file));
  // The app's profile is for the app alone. One that limits it, as a container may have, isn't left.
  const apps = new Set(
    theApps()
      .map(profileOf)
      .filter((said) => said.endsWith("(unconfined)")),
  );
  const inOne = bazhens().filter((one) => apps.has(profileOf(one)));
  need(inOne.length === 0, "The daemon doesn't run outside the app's profile");
  ok("the daemon runs outside the app's profile");
  liesOutside("/opt/Bazhen");
  await app.quits();

  sudo("env", "DEBIAN_FRONTEND=noninteractive", "apt-get", "purge", "-y", "bazhen-desktop");
  const gone = ["/opt/Bazhen", ENTRY, PROFILE, "/usr/share/doc/bazhen-desktop"];
  const left = gone.filter((path) => orNone(() => lstatSync(path) !== undefined, false));
  need(left.length === 0, `The package left ${left.join(" and ")}`);
  if (restricts === "1") {
    const loaded = sudo("cat", "/sys/kernel/security/apparmor/profiles");
    need(!loaded.includes("io.github.bazhen.app"), "Its profile is still loaded");
  }
  need(readFileSync(THEIRS, "utf8") === theirs, `The package changed ${THEIRS}`);
  await answers(opened);
  const second = await shell();
  await startsAnAgent(added);
  ok("removed, with nothing of it left, and Bazhen runs on");
  await endsBazhen([opened, second]);
}

async function refused(file: string): Promise<void> {
  const app = new App([file]);
  await until(`the notice. ${app.said}`, () => {
    need(app.ended === undefined, `It ended with ${app.ended} and no window: ${app.said}`);
    return once(windows().length > 0);
  });
  need(theApps().length === 0, "The app runs");
  need(app.said.includes("This computer needs the .deb"), `It says: ${app.said}`);
  const [window = ""] = windows();
  run("env", `DISPLAY=${display}`, "wmctrl", "-i", "-c", window.split(" ")[0] ?? "");
  const code = await until("the end of the AppImage", () => app.ended);
  need(code === 1, `It ended with ${code}`);
  await until("the end of its mount", () => once(mounts().length === 0));
  need(!existsSync(join(home, ".local/share/bazhen-app")), "It set Bazhen up");
  ok("it says in a window that this computer needs the .deb, and ends");
}

const TRIALS: Readonly<Record<string, (file: string) => Promise<void>>> = { image, deb, refused };
const [name = "", file = ""] = process.argv.slice(2);
const trial = TRIALS[name];
if (trial === undefined || file === "" || display === "") {
  console.error("usage: DISPLAY=<display> node tests/packed/try.ts image|deb|refused <file>");
  process.exit(2);
}
moveIn();
const began = Date.now();
await trial(resolve(file));
console.log(`ok: ${name}, in ${Math.round((Date.now() - began) / 1000)} seconds`);
