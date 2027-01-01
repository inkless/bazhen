// Tries the desktop app out of its .dmg on a Mac, as a person does who has nothing of Bazhen yet: copied
// to /Applications, opened, set up, used, quit and deleted.
//
//   node tests/packed/try-mac.ts <.dmg>
//
// It sends no signal: the app is asked to quit, and Bazhen ends by its own commands.
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { APP_ID } from "../../apps/electron/src/app-id.ts";
import {
  addedTo,
  all,
  answers,
  ask,
  bazhens,
  DESKTOP,
  endsBazhen,
  home,
  isMac,
  moveIn,
  need,
  ok,
  once,
  portIn,
  pressesSetUp,
  shell,
  startsAnAgent,
  until,
  versionIn,
  works,
} from "./trial.ts";

const APP = "/Applications/Bazhen.app";
const MOUNT = "/Volumes/Bazhen";

const run = (program: string, ...args: string[]) =>
  execFileSync(program, args, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });

const theApps = () => all().filter(({ exe }) => exe.startsWith(`${APP}/`));
const main = () => theApps().find(({ args }) => !args.join(" ").includes("--type="));

const logs = mkdtempSync("/tmp/bz-app.");

/** Opens the app as a double click does, and gives its debugging port once its page runs. */
async function opens(): Promise<string> {
  const log = join(logs, `${Date.now()}.log`);
  const said = () => (existsSync(log) ? readFileSync(log, "utf8") : "");
  const { status, stderr } = spawnSync(
    "open",
    ["--stdout", log, "--stderr", log, APP, "--args", "--remote-debugging-port=0"],
    { cwd: home, encoding: "utf8", env: DESKTOP },
  );
  need(status === 0, `open: ${stderr}`);
  const port = await until("the debugging port", () => portIn(said()));
  const page = await until("the page's process", () =>
    theApps().find(({ args }) => args.includes("--type=renderer")),
  );
  for (const { args } of theApps()) {
    need(!args.join(" ").includes("no-sandbox"), `It runs as ${args.join(" ")}`);
  }
  // Chromium gives it to each of its programs that it starts in the sandbox.
  need(
    page.args.some((arg) => arg.startsWith("--seatbelt-client=")),
    `Its page has no sandbox: ${page.args.join(" ")}`,
  );
  ok("its page has Chromium's sandbox, and no command line gives it up");
  return port;
}

/** Quits the app as its menu does, and sees it end with all that is its. */
async function quits(port: string): Promise<void> {
  const asked = spawnSync(
    "osascript",
    ["-e", "with timeout of 20 seconds", "-e", `quit app id "${APP_ID}"`, "-e", "end timeout"],
    { encoding: "utf8" },
  );
  if (asked.status !== 0) {
    // A Mac may want a person's word before one program asks another for something.
    console.log(`not quit by the Mac, but by Chromium's own port: ${asked.stderr.trim()}`);
    const got = await fetch(`http://127.0.0.1:${port}/json/version`);
    const socket = new WebSocket(JSON.parse(await got.text()).webSocketDebuggerUrl);
    await new Promise((done, failed) => {
      socket.addEventListener("open", done);
      socket.addEventListener("error", failed);
    });
    await ask(socket, "Browser.close", {});
  }
  await until("the end of all the app's processes", () => once(theApps().length === 0));
  ok("quit, with no process left");
}

/** Sees that nothing of Bazhen's lies in `at`, which goes. */
function liesOutside(at: string): void {
  const programs = bazhens();
  need(programs.length > 1, "Bazhen doesn't run");
  // It fails for a process that ended meanwhile, and still lists the others.
  const { stdout } = spawnSync(
    "lsof",
    ["-nP", "-w", "-Fpn", "-p", programs.map(({ pid }) => pid).join()],
    { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  );
  need(stdout.includes("bazhen-daemon"), `lsof lists nothing of Bazhen's: ${stdout}`);
  const its = [...stdout.split("\n"), ...programs.flatMap(({ exe, env }) => [exe, ...env])];
  const inApp = its.filter((one) => one.includes(at));
  need(inApp.length === 0, `Bazhen has of the app's: ${inApp.join("\n")}`);
  ok(`nothing of Bazhen's lies in ${at}: no program, folder, open file or variable`);
}

/** Sees that the Bazhen that runs is the app's own, byte for byte, so with its signature too. */
function isTheApps(): void {
  const carried = join(APP, "Contents/Resources/bazhen");
  const its = [...new Set(bazhens().map(({ exe }) => exe))].filter((exe) =>
    existsSync(join(carried, basename(exe))),
  );
  need(its.length > 1, `Of Bazhen runs only ${its.join(" ")}`);
  for (const exe of its) {
    const isSame = readFileSync(exe).equals(readFileSync(join(carried, basename(exe))));
    need(isSame, `${exe} isn't the app's`);
  }
  ok("what runs of Bazhen is what the app brought");
}

/** What a Mac says of an app to all that the app starts, so that it is seen whether Bazhen's has it. */
const ofAMac = (env: readonly string[]) =>
  env.filter((one) => /^(__CF|XPC_|Malloc|DYLD_)/.test(one)).join(" ") || "nothing";

/** What names our app among them: the daemon itself has none of these either (crates/bazhen/src/app_env.rs). */
const naming = (env: readonly string[]) =>
  env.filter(
    (one) =>
      one === `__CFBundleIdentifier=${APP_ID}` ||
      one.startsWith(`XPC_SERVICE_NAME=application.${APP_ID}.`) ||
      one === "MallocNanoZone=0",
  );

function isNotOfTheApp(): void {
  need(naming(main()?.env ?? []).length === 3, "The app itself isn't named by a Mac as we expect");
  const env = bazhens().flatMap((one) => one.env);
  need(
    env.some((one) => one.startsWith("BAZHEN_")),
    "No environment of Bazhen's can be read",
  );
  need(naming(env).length === 0, `Bazhen has of the app's: ${naming(env).join(" ")}`);
  ok("nothing of Bazhen's has a variable that names the app");
}

/** What a Mac gives every program of whoever is logged in: their ssh agent, and how they write. */
const EVERYONES = new Set(["SSH_AUTH_SOCK", "__CF_USER_TEXT_ENCODING"]);

const [file = ""] = process.argv.slice(2);
if (!isMac || file === "") {
  console.error("usage, on a Mac: node tests/packed/try-mac.ts <.dmg>");
  process.exit(2);
}
need(!existsSync(APP), `${APP} is there already`);
moveIn();
const began = Date.now();

run("hdiutil", "attach", resolve(file), "-nobrowse");
run("ditto", join(MOUNT, "Bazhen.app"), APP);
await quits(await opens());

const port = await opens();
await pressesSetUp(port);
const added = addedTo(main());
console.log(`of a Mac's own the app has: ${ofAMac(main()?.env ?? [])}`);
const opened = await works(versionIn(file));
isTheApps();
liesOutside(MOUNT);
liesOutside(APP);
isNotOfTheApp();
await quits(port);
run("hdiutil", "detach", MOUNT);
rmSync(APP, { recursive: true });
await answers(opened);
const second = await shell();
await startsAnAgent(added.filter((name) => !EVERYONES.has(name)));
const env = readFileSync(join(home, "agent-env"), "utf8").split("\n");
console.log(`of a Mac's own a new agent has: ${ofAMac(env)}`);
ok("ejected and deleted, and Bazhen runs on");
await endsBazhen([opened, second]);
console.log(`ok: dmg, in ${Math.round((Date.now() - began) / 1000)} seconds`);
