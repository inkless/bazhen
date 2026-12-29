// Tries the desktop app as the file people download, as a person does who has nothing of Bazhen yet:
//
//   node tests/packed/try.ts image <.AppImage>    set up, used, quit
//   node tests/packed/try.ts deb <.deb>           installed, set up, used, removed
//   node tests/packed/try.ts refused <.AppImage>  where the system refuses Chromium's sandbox
//
// It needs a display with a window manager, wmctrl, and sudo without a password. What it starts it ends
// as a person would, by closing the window or by Bazhen's own commands: it sends no signal.
import { type ChildProcess, execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, lstatSync, openSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import {
  addedTo,
  all,
  answers,
  bazhens,
  DESKTOP,
  display,
  endsBazhen,
  home,
  inProc,
  leadsTo,
  moveIn,
  need,
  ok,
  once,
  orNone,
  portIn,
  pressesSetUp,
  run,
  type Running,
  shell,
  startsAnAgent,
  until,
  versionIn,
  works,
} from "./trial.ts";

const ENTRY = "/usr/share/applications/io.github.bazhen.app.desktop";
/** The package's own profile, and the one docs/desktop-app.md has people write for a build of theirs. */
const PROFILE = "/etc/apparmor.d/io.github.bazhen.app";
const THEIRS = "/etc/apparmor.d/bazhen-desktop";

/** The AppArmor profile a process is in, with its mode. */
const profileOf = ({ pid }: Running) => inProc(pid, "attr/current").trim();
/** The user namespace a process is in; nothing where it may not be read. */
const usersOf = (pid: string) => leadsTo(`/proc/${pid}/ns/user`);
const theApps = () => all().filter(({ exe }) => /\/bazhen-desktop( \(deleted\))?$/.test(exe));
const mounts = () =>
  readFileSync("/proc/self/mounts", "utf8")
    .split("\n")
    .map((line) => line.split(" ")[1] ?? "")
    .filter((path) => path.includes("/.mount_"));

const windows = () =>
  spawnSync("wmctrl", ["-l"], { encoding: "utf8" }).stdout.split("\n").filter(Boolean);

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

/** Opens the app as the desktop does, then again to press "Set up", and gives it, set up. */
async function setsUp(command: readonly string[]): Promise<{ app: App; added: string[] }> {
  const first = new App(command);
  const main = await first.opens();
  await first.isSandboxed(main);
  await first.quits();

  const app = new App(command, "--remote-debugging-port=0");
  await app.opens();
  await pressesSetUp(await until("the debugging port", () => portIn(app.said)));
  const [again] = theApps().filter(({ args }) => !args.join(" ").includes("--type="));
  const added = addedTo(again);
  return { app, added };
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
