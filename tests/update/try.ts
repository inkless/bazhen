// `bazhen update` and `bazhen rollback` as a person runs them, between two releases built from different code
// (tests/update/two-versions.sh), over a shell that goes on. `node tests/update/try.ts <folder>
// [service | full <small disk>]`, with the folder those archives are in: as a service of the person's, or
// where the disk is full at first. A server on this computer stands in for GitHub: the
// `curl` first on the PATH sends what is for GitHub there, and the programs tried are those that ship.
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  renameSync,
  rmSync,
  statfsSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:https";
import { homedir, userInfo } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { gunzipSync, gzipSync } from "node:zlib";
import { type TarFile, tarred } from "../../scripts/tar.ts";

if (!existsSync("/etc/bazhen-disposable-host")) {
  console.error(
    "tests/update starts Bazhen and its terminals, so it runs only on a host that exists to be thrown away. Never create /etc/bazhen-disposable-host on a machine you work on.",
  );
  process.exit(2);
}

const [folder = "", how, small = ""] = process.argv.slice(2);
// In /tmp, as a socket's path has little room. systemd reads a service's file in the person's own home alone.
const home =
  how === "service" ? homedir() : mkdtempSync(join(how === "full" ? small : "/tmp", "bz-up."));
const bin = join(home, "bin");
const versions = join(home, ".local/share/bazhen-versions");
const data = join(home, ".local/share/bazhen");
const run = how === "service" ? (process.env["XDG_RUNTIME_DIR"] ?? "") : join(home, "run");
const env = {
  HOME: home,
  USER: userInfo().username,
  LOGNAME: userInfo().username,
  LANG: "C.UTF-8",
  SHELL: "/bin/sh",
  PATH: `${bin}:/usr/bin:/bin:/usr/sbin:/sbin`,
  XDG_RUNTIME_DIR: run,
  TMPDIR: run,
  BAZHEN_PORT: "6399",
};

const ok = (what: string) => console.log(`ok: ${what}`);
function need(holds: boolean, what: string): asserts holds {
  if (!holds) throw new Error(what);
}

interface Ran {
  code: number | null;
  said: string;
}

/** Runs `program` to its end, with what it says on both streams. This process answers meanwhile. */
async function ran(program: string, ...args: string[]): Promise<Ran> {
  const child = spawn(program, args, {
    env,
    cwd: home,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let said = "";
  for (const stream of [child.stdout, child.stderr]) {
    stream.setEncoding("utf8").on("data", (text: string) => (said += text));
  }
  const code = await new Promise<number | null>((resolve, reject) => {
    child.on("error", reject).on("exit", resolve);
  });
  console.log(
    `$ ${[program.replace(home, "~"), ...args].join(" ")}   [${code}]\n${said.trimEnd()}`,
  );
  return { code, said };
}
const bazhen = async (...args: string[]) => ran(join(versions, "current/bazhen"), ...args);
async function done(...args: string[]): Promise<string> {
  const { code, said } = await bazhen(...args);
  need(code === 0, `bazhen ${args.join(" ")} failed`);
  return said;
}

const archives = readdirSync(folder).filter((name) => name.endsWith(".tar.gz"));
/** The system the archives are for, by their names. */
const system = archives[0]?.replace(/^bazhen-0\.\d\.0-|\.tar\.gz$/g, "") ?? "";
const archiveOf = (version: string) => `bazhen-${version}-${system}.tar.gz`;
const built = (version: string) => readFileSync(join(folder, archiveOf(version)));

/**
 * How a version fails: at its start; there, once it has changed the database, or has filled the disk too; or
 * after it answered.
 */
type Fault = "start" | "changed" | "full" | "crash";
/** 0.2.0 as `version`, with that `fault`. */
function broken(version: string, fault: Fault): Buffer {
  const tar = gunzipSync(built("0.2.0"));
  const files: TarFile[] = [];
  const text = (at: number, length: number) =>
    tar.toString("latin1", at, at + length).replace(/\0.*$/s, "");
  for (let at = 0; tar[at] !== 0;) {
    const size = parseInt(text(at + 124, 12), 8);
    const name = text(at, 100).replace("bazhen-0.2.0-", `bazhen-${version}-`);
    const held = tar.subarray(at + 512, at + 512 + size);
    files.push({
      name: name.endsWith("/bazhen-daemon") ? `${name}-real` : name,
      mode: parseInt(text(at + 100, 8), 8),
      data: Buffer.from(held),
    });
    at += 512 + Math.ceil(size / 512) * 512;
  }
  const fails = 'echo "broken on purpose" >&2; exit 1';
  const real = '"$here/bazhen-daemon-real"';
  // 0.2.0 does this one by itself, also as a service, which starts it by another word than a person.
  if (fault === "changed") {
    const name = `bazhen-${version}-${system}/fails`;
    files.push({ name, mode: 0o644, data: Buffer.from("") });
  }
  const starts = {
    start: `check) exec ${real} "$@" ;;
  *) ${fails} ;;`,
    changed: `*) exec ${real} "$@" ;;`,
    full: `start) [ -e "$here/filler" ] && exec ${real} start
    ${real} start && "$here/bazhen" stop; cat /dev/zero >"$here/filler"; ${fails} ;;
  *) exec ${real} "$@" ;;`,
    crash: `*) exec ${real} "$@" ;;`,
  }[fault];
  const script = `#!/bin/sh
here=$(dirname "$0")
case "$1" in
  fits) ${real} fits | sed 's/"0\\.2\\.0"/"${version}"/' ;;
  ${starts}
esac
`;
  files.push({
    name: `bazhen-${version}-${system}/bazhen-daemon`,
    mode: 0o755,
    data: Buffer.from(script),
  });
  return gzipSync(tarred(files, 0));
}

/** What GitHub has, by its path. */
const files = new Map<string, Buffer>();
const RELEASES = "/inkless/bazhen/releases";
function release(version: string, archive: Buffer, summed: Buffer = archive): void {
  const sum = createHash("sha256").update(summed).digest("hex");
  const name = archiveOf(version);
  const latest = {
    version,
    date: "2027-02-14",
    news: ["Tried here."],
    holder: "1.0",
  };
  files.set(`${RELEASES}/latest/download/latest.json`, Buffer.from(JSON.stringify(latest)));
  files.set(`${RELEASES}/download/v${version}/SHA256SUMS`, Buffer.from(`${sum}  ${name}\n`));
  files.set(`${RELEASES}/download/v${version}/${name}`, archive);
}

/** Has a server answer in GitHub's place, which sends each request on to where its files are stored. */
async function github(): Promise<() => void> {
  const [key, cert] = [join(home, "key.pem"), join(home, "cert.pem")];
  const stored = "release-assets.githubusercontent.com";
  execFileSync(
    "openssl",
    `req -x509 -newkey rsa:2048 -nodes -days 2 -keyout ${key} -out ${cert} -subj /CN=github.com -addext`
      .split(" ")
      .concat(`subjectAltName=DNS:github.com,DNS:${stored}`),
    { stdio: "ignore" },
  );
  const server = createServer(
    { key: readFileSync(key), cert: readFileSync(cert) },
    (asked, answer) => {
      const [path, file] = [...files].find(([kept]) => kept === asked.url) ?? [];
      if (file === undefined) {
        answer.writeHead(404).end();
      } else if (asked.headers.host === "github.com") {
        answer.writeHead(302, { location: `https://${stored}${path}` }).end();
      } else {
        answer.writeHead(200, { "content-type": "application/octet-stream" }).end(file);
      }
    },
  );
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  need(address !== null && typeof address === "object", "the server has no port");
  const { port } = address;
  const to = [`github.com:443:127.0.0.1:${port}`, `${stored}:443:127.0.0.1:${port}`];
  const curl = `#!/bin/sh
[ "$1" = -q ] || exit 2
shift
exec /usr/bin/curl -q --cacert '${cert}' --connect-to ${to[0]} --connect-to ${to[1]} "$@"
`;
  writeFileSync(join(bin, "curl"), curl, { mode: 0o755 });
  return () => server.close();
}

/** A `claude` that says it was given work, as Claude Code does through Bazhen's hook, and stays. */
function standInClaude(): void {
  const script = `#!/bin/sh
[ "$1" != --version ] || { echo "2.1.0 (Claude Code)"; exit 0; }
for arg; do [ "\${prev-}" = --session-id ] && session=$arg; prev=$arg; done
printf '{"session_id":"%s","prompt":"","prompt_id":"p-0"}' "\${session-}" |
  "${versions}/current/bazhen-hook" UserPromptSubmit
exec sleep 100000
`;
  writeFileSync(join(bin, "claude"), script, { mode: 0o755 });
}
/** The holders of the shell and the agent, which live as long as those do. */
async function holders(): Promise<string> {
  const pids = [...(await done("doctor")).matchAll(/ pid (\d+), /g)].map(([, pid]) => pid);
  need(pids.length === 2, `doctor names ${pids.length} terminals, not two`);
  return pids.join(" and ");
}
const runs = async (version: string) => {
  const status = await done("status");
  need(status.startsWith(`bazhen ${version} `), `${version} doesn't run`);
};
/** Whether the database is one that 0.2.0 changed: 0.1.0 can't open it then. */
async function isChanged(): Promise<boolean> {
  const old = join(versions, "0.1.0/bazhen-daemon");
  const { said } = await ran(old, "fits");
  return said.includes('"tooNew"');
}
const setAside = () => readdirSync(data).filter((name) => name.startsWith("bazhen-set-aside-"));

async function begun(): Promise<void> {
  const unpacked = join(home, "unpacked");
  mkdirSync(unpacked);
  execFileSync("tar", ["xzf", join(folder, archiveOf("0.1.0")), "-C", unpacked]);
  const first = await ran(join(unpacked, `bazhen-0.1.0-${system}/bazhen`), "install");
  need(first.code === 0, "0.1.0 can't be installed");
  if (how === "service") await done("service", "install");
  else await done("start");
  await runs("0.1.0");
}

async function until(what: string, holds: () => boolean | Promise<boolean>): Promise<void> {
  for (let tries = 0; tries < 600; tries++) {
    if (await holds()) return;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  need(false, `it never was so: ${what}`);
}
/** Until 0.2.0 answers, or a version that is made of its programs. */
const answers = async () =>
  until("0.2.0 answers", async () => {
    const { said } = await ran(join(versions, "0.1.0/bazhen"), "status");
    return said.startsWith("bazhen 0.2.0 ");
  });
/** Has the daemon of `version` crash once it answers, and again at each start after that. */
async function crashes(version: string): Promise<void> {
  await answers();
  writeFileSync(join(versions, version, "crash"), "");
}
/** Has `version` be the one in use, as `ln -sfn` does. */
function leadTo(version: string): void {
  const link = join(versions, "current");
  symlinkSync(version, `${link}.by-hand`);
  renameSync(`${link}.by-hand`, link);
}

/** From versions that can't be used: each time 0.1.0 goes on, over the same `terminals`. */
async function refused(terminals: string): Promise<void> {
  release("0.1.1", built("0.2.0"), Buffer.from("another"));
  const damaged = await bazhen("update", "--yes");
  need(damaged.code === 1 && damaged.said.includes("came damaged"), "a wrong sum was taken");
  need(!existsSync(join(versions, "0.1.1")), "what came damaged was put in place");
  await runs("0.1.0");
  ok("a release that isn't what its sum says is left out");

  let aside = 0;
  for (const [version, fault, what] of [
    ["0.1.1", "start", "doesn't start"],
    ["0.1.2", "changed", "doesn't start and has changed the database"],
    ["0.1.3", "crash", "answers and then crashes, each time it is started"],
  ] as const) {
    release(version, broken(version, fault));
    const [back] = await Promise.all([
      bazhen("update", "--yes"),
      fault === "crash" ? crashes(version) : undefined,
    ]);
    if (fault === "crash") {
      need(back.said.includes("0.1.3 ended right after its start"), "it didn't see the crash");
    }
    if (fault !== "start") aside += 1;
    need(back.code === 1 && back.said.includes("so 0.1.0 runs again"), "it didn't go back");
    await runs("0.1.0");
    need(!(await isChanged()), "the database isn't the one from before");
    need(setAside().length === aside, "what was set aside is another number");
    need((await holders()) === terminals, "the terminals are others");
    ok(`goes back from one that ${what}`);
  }
}

async function updated(): Promise<void> {
  release("0.2.0", built("0.2.0"));
  need((await done("update", "--yes")).includes("Bazhen 0.2.0 runs"), "it wasn't updated");
  await runs("0.2.0");
  need(await isChanged(), "0.2.0 has a table more, and the database hasn't");
  const again = await done("update", "--yes");
  need(again.includes("Bazhen 0.2.0 is the newest."), "it isn't the newest");
}

/**
 * Runs the program given in a terminal of its own, and closes that once it has said the words before it. Its
 * session is then hung up, which this wants to have ended it.
 */
const IN_A_TERMINAL_THAT_CLOSES = `
import os, pty, sys
words, program = sys.argv[1].encode(), sys.argv[2:]
pid, terminal = pty.fork()
if pid == 0:
    os.execv(program[0], program)
said = b""
while words not in said:
    said += os.read(terminal, 4096)
os.close(terminal)
print(said.decode())
_, status = os.waitpid(pid, 0)
sys.exit(0 if os.WIFSIGNALED(status) else "it outlived its terminal")
`;
/** Updates to 0.2.0 in a terminal that is closed in the middle of it. */
async function updatedAsTheTerminalCloses(): Promise<void> {
  release("0.2.0", built("0.2.0"));
  const words = "From here on it finishes by itself.";
  const update = [join(versions, "current/bazhen"), "update", "--yes"];
  const closed = await ran("python3", "-c", IN_A_TERMINAL_THAT_CLOSES, words, ...update);
  need(closed.code === 0, "the terminal wasn't closed in the middle");
  await until("the update is through", () =>
    readFileSync(join(versions, "turned.json"), "utf8").includes('"updated"'),
  );
  await runs("0.2.0");
  need(await isChanged(), "0.2.0 has a table more, and the database hasn't");
}

/** Puts a copy of the database at `path` in its place, by hand, and what was there in the new folder `moved`. */
function putInPlace(path: string, moved: string): void {
  const database = join(data, "bazhen.db");
  mkdirSync(join(home, moved));
  for (const end of ["", "-wal", "-shm"]) {
    if (existsSync(database + end)) renameSync(database + end, join(home, moved, `db${end}`));
  }
  copyFileSync(path, database);
}

/** Goes back to 0.1.0 as docs/upgrades.md has a person do it. */
async function backByHand(): Promise<void> {
  await done("stop");
  leadTo("0.1.0");
  const [copy] = readdirSync(data).filter((name) => name.startsWith("bazhen-before-upgrade-"));
  need(copy !== undefined, "there is no copy to go back to");
  putInPlace(join(data, copy), "moved");
  await done("start");
  await runs("0.1.0");
  ok("goes back by the steps in the docs");
}

/** From a version that changes the database, fills the disk and ends: nobody can open a database then. */
async function filled(): Promise<void> {
  release("0.2.1", broken("0.2.1", "full"));
  const { code, said } = await bazhen("update", "--yes");
  need(code === 1 && said.includes("the disk is full"), "it doesn't say why");
  need(said.includes("the way back to 0.1.0 failed"), "it doesn't say what came of it");
  need(readlinkSync(join(versions, "current")) === "0.2.1", "the link left the database's version");
  // Its programs find a filler there, and leave the disk alone from here on.
  writeFileSync(join(versions, "0.2.1/filler"), "");
  await done("start");
  await answers();
  need(await isChanged(), "the database isn't the new one's");
  ok("on a disk filled on the way back nothing is lost, and Bazhen starts once there is room");
}

/** A start of 0.1.0 by systemd waits for the lock while the link turns to 0.2.0. */
async function overtaken(): Promise<void> {
  await done("stop");
  leadTo("0.1.0");
  const lock = join(run, "bazhen/bazhen.sock.lock");
  const holder = spawn("flock", [lock, "cat"], {
    stdio: ["pipe", "ignore", "inherit"],
  });
  await until("the lock is held", async () => (await ran("flock", "-n", lock, "true")).code !== 0);
  const shown = async (name: string) =>
    (await ran("systemctl", "--user", "show", "--value", `--property=${name}`, "bazhen")).said;
  await ran("systemctl", "--user", "start", "bazhen");
  const pid = (await shown("MainPID")).trim();
  const program = () => readlinkSync(`/proc/${pid}/exe`);
  await until("0.1.0 waits", () => program() === join(versions, "0.1.0/bazhen-daemon"));
  leadTo("0.2.0");
  holder.stdin.end();
  await answers();
  need(program() === join(versions, "0.2.0/bazhen-daemon"), "another version runs");
  need((await shown("MainPID")).trim() === pid, "it is another process");
  need((await shown("NRestarts")).trim() === "0", "systemd had to start it again");
  ok("a start of 0.1.0 that waited while 0.2.0 was put in use became that");
}

/** Runs the program given in a terminal, and answers there once it has said the words before it. */
const ANSWERED = `
import os, pty, sys
words, program = sys.argv[1].encode(), sys.argv[2:]
pid, terminal = pty.fork()
if pid == 0:
    os.execv(program[0], program)
said, is_answered = b"", False
while True:
    try:
        more = os.read(terminal, 4096)
    except OSError:
        break
    if not more:
        break
    said += more
    if not is_answered and words in said:
        os.write(terminal, b"y\\n")
        is_answered = True
print(said.decode())
_, status = os.waitpid(pid, 0)
sys.exit(os.waitstatus_to_exitcode(status))
`;
/** Goes back from 0.2.0, with a yes to `question`, and gives what it said. */
async function wentBack(question: string): Promise<string> {
  const rollback = [join(versions, "current/bazhen"), "rollback"];
  const { code, said } = await ran("python3", "-c", ANSWERED, question, ...rollback);
  need(code === 0 && said.includes("Bazhen 0.1.0 runs"), "it didn't go back");
  await runs("0.1.0");
  need(!(await isChanged()), "the database isn't the one from before");
  const left = readdirSync(data).filter((name) => /^bazhen-(untouched|tried|carrying)/.test(name));
  need(left.length === 0, `it left ${left.join(", ")}`);
  return said;
}

/** A device paired before every update. Its key is nobody's: this looks at what Bazhen says of it alone. */
const DEVICE = "dev_019000000000700080000000000000d1";
function paired(): void {
  const database = new DatabaseSync(join(data, "bazhen.db"));
  database.exec("PRAGMA busy_timeout = 5000");
  database
    .prepare(
      `INSERT INTO devices (id, name, kind, public_key, paired_at, last_seen_at)
       VALUES (?, 'phone', 'browser', ?, ?, ?)`,
    )
    .run(DEVICE, Buffer.alloc(65, 4), new Date().toISOString(), new Date().toISOString());
  database.close();
}
const isLetIn = async () => (await done("devices")).includes(DEVICE);

async function made(): Promise<string> {
  const said = await done("tasks", "create", "--title", "Tried here", "--brief", "Nothing");
  return /created (\S+) in/.exec(said)?.[1] ?? "none";
}
/** A task that 0.2.0 recorded, and what was said as it was left. */
interface Left {
  task: string;
  said: string;
}

/** Back over a changed database, where the `terminals` from before the update go on. */
async function wentBackByWish(terminals: string): Promise<Left> {
  const task = await made();
  await done("shells", "open");
  need(await isLetIn(), "the device wasn't paired");
  await done("devices", "revoke", DEVICE);
  const said = await wentBack("Close these and go back? [y/N]");
  need(said.includes(`1 task: ${task} "Tried here"`), "it doesn't name the task that is lost");
  need((await holders()) === terminals, "the terminals are others, or one opened since goes on");
  need(!(await isLetIn()), "a device revoked since is let in again");
  need((await made()) !== task, "the number of a lost task was given again");
  ok("goes back over a changed database, and what was revoked since stays so");
  return { task, said };
}

const programOf = async (pid: string) => ran("ps", "-p", pid, "-o", "args=");
/** The same where 0.2.0 doesn't run: 0.1.0 ends an agent opened since as it starts, and no shell. */
async function wentBackWithNothingRunning(): Promise<Left> {
  await updated();
  const task = await made();
  await done("shells", "open");
  await done("agents", "launch", "claude-code", "--dir", home);
  await done("stop");
  const said = await wentBack("Go back all the same? [y/N]");
  const [agent, shell] = [
    /^ {2}(?:@|the agent ).*\(pid (\d+)\)/m,
    /^ {2}the shell .*\(pid (\d+)\)/m,
  ].map((line) => line.exec(said)?.[1]);
  need(agent !== undefined && shell !== undefined, "it doesn't say the pids");
  await until("0.1.0 ended the agent", async () => (await programOf(agent)).code !== 0);
  need((await programOf(shell)).said.includes("bazhen-holder"), "the shell didn't run on");
  ok("goes back where nothing runs: the agent opened since is ended, and the shell runs on");
  return { task, said };
}

/** Has 0.2.0's database again that was left, as docs/upgrades.md has a person do it. */
async function hadTheNewerAgain({ task, said }: Left): Promise<void> {
  const aside = /The newer database is (\/\S+)/.exec(said)?.[1];
  need(aside !== undefined, "it doesn't name the newer database");
  need((await bazhen("tasks", "show", task)).code !== 0, "0.1.0 has the task that is lost");
  await updated();
  await done("stop");
  putInPlace(aside, "moved-again");
  await done("start");
  await runs("0.2.0");
  need((await done("tasks", "show", task)).includes("Tried here"), "the task isn't there again");
  ok("has the newer database again by the steps in the docs, and what was recorded in it");
}

async function tried(): Promise<void> {
  await begun();
  paired();
  if (how === "full") {
    // Bazhen keeps a copy of its own program, which it makes once it answers.
    const own = join(home, ".local/state/bazhen/daemon/bazhen-daemon");
    await until("its program is kept", () => existsSync(own));
    // Little enough that the archive has no room, and a running Bazhen has some.
    const { bavail, bsize } = statfsSync(home);
    const filler = join(home, "filler");
    writeFileSync(filler, Buffer.alloc(bavail * bsize - 8 * 1024 * 1024));
    release("0.2.0", built("0.2.0"));
    const full = await bazhen("update", "--yes");
    need(full.code === 1 && full.said.includes("the disk is full"), "it doesn't say why");
    await runs("0.1.0");
    rmSync(filler);
    await updated();
    ok("on a full disk nothing changes, and once there is room it is updated");
    await backByHand();
    await filled();
    return;
  }
  await done("shells", "open");
  standInClaude();
  await done("agents", "launch", "claude-code", "--dir", home);
  const terminals = await holders();
  await refused(terminals);
  if (how === undefined) {
    await updatedAsTheTerminalCloses();
    need((await holders()) === terminals, "the terminals are others");
    ok("finishes by itself where its terminal closes in the middle");
    await backByHand();
  }
  await updated();
  need((await holders()) === terminals, "the terminals are others");
  if (how === "service") {
    const status = await done("service", "status");
    need(status.includes("runs: yes, as the service"), "it left its service");
    await overtaken();
    need((await holders()) === terminals, "the terminals are others after a start that waited");
  }
  ok("from 0.1.0 to 0.2.0, whose database is another one, and the shell and the agent run on");
  let left = await wentBackByWish(terminals);
  if (how === undefined) left = await wentBackWithNothingRunning();
  await hadTheNewerAgain(left);
}

mkdirSync(bin, { recursive: true });
// Where agents get their PATH from. A service asks the shell of the account, and bash reads no .profile where
// it has a .bash_profile, as on GitHub's runners.
for (const file of [".profile", ".bash_profile", ".zprofile"]) {
  writeFileSync(join(home, file), `export PATH='${env.PATH}'\n`);
}
if (how !== "service") mkdirSync(run, { mode: 0o700 });
const close = await github();
try {
  await tried();
} finally {
  await bazhen("stop");
  close();
}
