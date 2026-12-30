// The install script (install/install.sh) as a person runs it, piped into a shell: on a computer with
// nothing on it, over each kind of Bazhen that may be there, and where something is wrong.
// `node tests/install/try.ts <folder> [<small disk>]`, with the folder a release's archive is in, 0.1.0's. Where
// 0.2.0's is there too (tests/update/two-versions.sh), it goes from one to the other. A server on this
// computer stands in for GitHub: the `curl` first on the PATH sends what is for GitHub there. The script
// has no other address of its own to be given, so that nobody can be given one with it.
import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import {
  appendFileSync,
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  rmSync,
  statfsSync,
  symlinkSync,
  truncateSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:https";
import { userInfo } from "node:os";
import { basename, delimiter, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync, gzipSync } from "node:zlib";
import { bazhenHere } from "../../apps/electron/src/bazhen-here.ts";
import { tarred } from "../../scripts/tar.ts";

if (!existsSync("/etc/bazhen-disposable-host")) {
  console.error(
    "tests/install installs and starts Bazhen, so it runs only on a host that exists to be thrown away. Never create /etc/bazhen-disposable-host on a machine you work on.",
  );
  process.exit(2);
}

const [folder = "", small] = process.argv.slice(2);
const isMac = process.platform === "darwin";
const script = readFileSync(
  fileURLToPath(new URL("../../install/install.sh", import.meta.url)),
  "utf8",
);
/** Each as `sh` is one: bash too then holds to the standard. */
const SHELLS = isMac
  ? [["/bin/sh"], ["/bin/dash"]]
  : [["/usr/bin/dash"], ["/usr/bin/bash", "--posix"]];

const passed: string[] = [];
const ok = (what: string) => {
  console.log(`ok: ${what}`);
  passed.push(what);
};
const leftOut: string[] = [];
function need(holds: boolean, what: string): asserts holds {
  if (!holds) throw new Error(what);
}

const work = mkdtempSync("/tmp/bz-in.");
const program = (path: string, text: string) => {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, `#!/bin/sh\n${text}\n`, { mode: 0o755 });
};

// ---- What stands in for GitHub

const archives = readdirSync(folder).filter((name) => name.endsWith(".tar.gz"));
const system = archives[0]?.replace(/^bazhen-0\.\d\.0-|\.tar\.gz$/g, "") ?? "";
const archiveOf = (version: string) => `bazhen-${version}-${system}.tar.gz`;
const built = (version: string) => readFileSync(join(folder, archiveOf(version)));
const hasTwo = archives.includes(archiveOf("0.2.0"));

type Answer =
  | { is: "file"; data: Buffer }
  /** Sent on by http, where it can be read by whoever is on the way. */
  | { is: "http" }
  /** The connection ends in the middle of it. */
  | { is: "cut"; data: Buffer }
  /** Nothing comes any more after its first half, which `halfway` hears of. */
  | { is: "stalled"; data: Buffer; halfway: () => void };
const RELEASES = "/inkless/bazhen/releases";
const LATEST = `${RELEASES}/latest/download/latest.json`;
const sumsOf = (version: string) => `${RELEASES}/download/v${version}/SHA256SUMS`;
const addressOf = (version: string) => `${RELEASES}/download/v${version}/${archiveOf(version)}`;
const answers = new Map<string, Answer>();
let asked: string[] = [];

const file = (data: string | Buffer): Answer => ({ is: "file", data: Buffer.from(data) });
const latest = (version: string) => ({
  version,
  date: "2027-02-14",
  news: ['Tried here: "version": "9.9.7".'],
  holder: "1.0",
});
const sum = (data: Buffer) => createHash("sha256").update(data).digest("hex");
/** Has GitHub's newest release be `version`, whole, beside `others`. */
function release(version: string, ...others: string[]): void {
  answers.clear();
  answers.set(LATEST, file(JSON.stringify(latest(version))));
  for (const its of [version, ...others]) {
    const data = built(its);
    // As a release has it, with the archives of the other systems.
    const another = `${"0".repeat(64)}  bazhen-${its}-another-system.tar.gz\n`;
    answers.set(sumsOf(its), file(`${another}${sum(data)}  ${archiveOf(its)}\n`));
    answers.set(addressOf(its), { is: "file", data });
  }
}

const STORED = "release-assets.githubusercontent.com";
const cert = join(work, "cert.pem");
async function github(): Promise<{ port: number; close: () => void }> {
  const key = join(work, "key.pem");
  execFileSync(
    "openssl",
    `req -x509 -newkey rsa:2048 -nodes -days 2 -keyout ${key} -out ${cert} -subj /CN=github.com -addext`
      .split(" ")
      .concat(`subjectAltName=DNS:github.com,DNS:${STORED}`),
    { stdio: "ignore" },
  );
  const server = createServer({ key: readFileSync(key), cert: readFileSync(cert) }, (it, reply) => {
    // The address it is sent on to is the table's own, never what was asked for.
    const [path, answer] = [...answers].find(([known]) => known === it.url) ?? [];
    if (it.headers.host === "github.com") {
      asked.push(it.url ?? "");
      need(it.headers["user-agent"] === "Bazhen", `it says of itself ${it.headers["user-agent"]}`);
      if (answer === undefined) reply.writeHead(404).end("Not Found");
      else {
        const by = answer.is === "http" ? "http" : "https";
        reply.writeHead(302, { location: `${by}://${STORED}${path}` }).end();
      }
      return;
    }
    if (answer === undefined || answer.is === "http") {
      reply.writeHead(404).end();
      return;
    }
    const { data } = answer;
    reply.writeHead(200, {
      "content-type": "application/octet-stream",
      "content-length": data.length,
    });
    if (answer.is === "file") reply.end(data);
    else {
      reply.write(data.subarray(0, data.length / 2), () => {
        if (answer.is === "cut") reply.destroy();
        else answer.halfway();
      });
    }
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  need(address !== null && typeof address === "object", "the server has no port");
  return {
    port: address.port,
    close: () => {
      server.close();
      server.closeAllConnections();
    },
  };
}
const server = await github();

// ---- A person, with a home folder and programs of their own

/** Written to by each stand-in that is run. */
const started = join(work, "started");
const startedNow = () => (existsSync(started) ? readFileSync(started, "utf8").trim() : "");

let people = 0;
class Person {
  readonly at: string;
  readonly home: string;
  /** First on their PATH. */
  readonly bin: string;
  readonly versions: string;
  path: string[];
  env: Record<string, string>;

  constructor(home?: string) {
    people += 1;
    this.at = join(work, String(people));
    this.home = home ?? join(this.at, "home");
    this.bin = join(this.at, "bin");
    this.versions = join(this.home, ".local/share/bazhen-versions");
    const run = join(this.at, "run");
    for (const dir of [this.home, this.bin]) mkdirSync(dir, { recursive: true });
    mkdirSync(run, { mode: 0o700 });
    this.path = [this.bin, "/usr/bin", "/bin", "/usr/sbin", "/sbin"];
    this.env = {
      HOME: this.home,
      USER: userInfo().username,
      LOGNAME: userInfo().username,
      LANG: "C.UTF-8",
      SHELL: "/bin/sh",
      TERM: "xterm-256color",
      XDG_RUNTIME_DIR: run,
      TMPDIR: run,
      BAZHEN_PORT: "6399",
      // Where nothing listens: a release's version would ask GitHub for a newer one.
      HTTPS_PROXY: "http://127.0.0.1:9",
    };
    const to = ["github.com", STORED].map(
      (host) => `--connect-to ${host}:443:127.0.0.1:${server.port}`,
    );
    program(
      join(this.bin, "curl"),
      `echo curl >>'${started}'
[ "$1" = -q ] || exit 2
shift
exec /usr/bin/curl -q --noproxy '*' --cacert '${cert}' ${to.join(" ")} "$@"`,
    );
  }

  /** A program first on their PATH that does `text`. */
  has(name: string, text: string): this {
    program(join(this.bin, name), text);
    return this;
  }

  /** A `bazhen` at `path`, somebody else's, which writes down that it was run. */
  hasBazhen(path: string): this {
    program(path, `echo bazhen >>'${started}'`);
    return this;
  }

  /** Nothing on their PATH but what the script may use, less `missing`. */
  lacks(...missing: string[]): this {
    const tools =
      "sh cat cut getconf grep gzip head id mktemp readlink rm sed sha256sum shasum sysctl tar tr uname";
    const only = join(this.at, "only");
    mkdirSync(only);
    for (const tool of tools.split(" ")) {
      const from = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map((dir) => join(dir, tool));
      const found = from.find((path) => existsSync(path));
      if (found !== undefined && !missing.includes(tool)) symlinkSync(found, join(only, tool));
    }
    if (missing.includes("curl")) rmSync(join(this.bin, "curl"));
    this.path = [this.bin, only];
    return this;
  }

  private get environment() {
    return { ...this.env, PATH: this.path.join(delimiter) };
  }

  /** Runs `argv` to its end, giving it `input`, or `typing` once it has said `after` or that came about. */
  async runs(
    argv: readonly string[],
    input: string,
    typing?: { after: string | Promise<void>; text: string },
  ): Promise<{ code: number | null; said: string }> {
    const [command = "", ...args] = argv;
    const child = spawn(command, args, {
      env: this.environment,
      cwd: this.at,
      stdio: ["pipe", "pipe", "pipe"],
    });
    // A shell that ends early reads no further.
    child.stdin.on("error", () => {});
    let said = "";
    let isTyped = false;
    const types = () => {
      if (!isTyped) child.stdin.write(typing?.text ?? "");
      isTyped = true;
    };
    const after = typing?.after;
    if (after instanceof Promise) void after.then(types);
    for (const stream of [child.stdout, child.stderr]) {
      stream.setEncoding("utf8").on("data", (text: string) => {
        said += text;
        if (typeof after === "string" && said.includes(after)) types();
      });
    }
    if (typing === undefined) child.stdin.end(input);
    let late: NodeJS.Timeout | undefined;
    const code = await new Promise<number | null>((resolve, reject) => {
      child.on("error", reject).on("close", resolve);
      const tooLong = () => reject(new Error(`${argv.join(" ")} doesn't end. It said:\n${said}`));
      late = setTimeout(tooLong, 180_000);
    });
    clearTimeout(late);
    return { code, said: said.replaceAll("\r", "") };
  }

  /** Pipes the script into `shell`, as the line on the site does. */
  async installs(shell: readonly string[]) {
    asked = [];
    rmSync(started, { force: true });
    const { code, said } = await this.runs(shell, script);
    console.log(`$ install.sh | ${basename(shell[0] ?? "")}   [${code}]\n${said.trimEnd()}`);
    return { code, said };
  }

  /** The same in a terminal, where they type `text` once it says `after`, or once that came about. */
  async installsInTerminal(shell: readonly string[], after: string | Promise<void>, text: string) {
    asked = [];
    rmSync(started, { force: true });
    const piped = join(this.at, "install.sh");
    writeFileSync(piped, script);
    const line = `cat '${piped}' | ${shell.join(" ")}`;
    // Not `script`, which on a Mac refuses the socket that a child of Node's has for its stdin. A Mac's
    // Python (3.9) sees the end only where reading fails, as it does on Linux; there it reads nothing.
    const terminal = `
import os, pty, sys
def read(terminal):
    data = os.read(terminal, 1024)
    if not data: raise OSError
    return data
sys.exit(os.waitstatus_to_exitcode(pty.spawn(sys.argv[1:], read)) and 1)`;
    // Python has a home of its own: a Mac's keeps a cache there.
    const itsHome = `HOME=${join(this.at, "run")}`;
    const theirs = ["/usr/bin/env", `HOME=${this.home}`, "/bin/sh", "-c", line];
    const argv = ["/usr/bin/env", itsHome, "python3", "-c", terminal, ...theirs];
    const { code, said } = await this.runs(argv, "", { after, text });
    console.log(`$ install.sh, in a terminal   [${code}]\n${said.trimEnd()}`);
    return { code, said };
  }

  async bazhen(...args: string[]): Promise<string> {
    const { code, said } = await this.runs([join(this.versions, "current/bazhen"), ...args], "");
    console.log(`$ bazhen ${args.join(" ")}   [${code}]\n${said.trimEnd()}`);
    need(code === 0, `bazhen ${args.join(" ")} failed`);
    return said;
  }

  /** Everything in their home folder; with when each was last changed, a file made and removed shows too. */
  sees(withTimes: boolean, within = this.home): string {
    const names = readdirSync(within, { recursive: true, encoding: "utf8" });
    return ["", ...names.toSorted()]
      .map((name) => {
        const it = lstatSync(join(within, name));
        return `${name} ${it.mode} ${it.isDirectory() ? "" : it.size} ${withTimes ? it.mtimeMs : ""}`;
      })
      .join("\n");
  }
}

/** `person` is told `words`, and nothing at all was done: nothing written, asked, or run of Bazhen's. */
async function refuses(what: string, person: () => Person, ...words: string[]): Promise<void> {
  for (const shell of SHELLS) {
    const they = person();
    const before = they.sees(true);
    const { code, said } = await they.installs(shell);
    need(code === 1, `it ended with ${code}`);
    for (const word of words) need(said.includes(word), `it doesn't say: ${word}`);
    need(they.sees(true) === before, "something in the home folder was changed");
    need(startedNow() === "", `it ran: ${startedNow()}`);
    need(asked.length === 0, `it asked GitHub for ${asked.join(", ")}`);
  }
  ok(`refused, with nothing done: ${what}`);
}

/** With GitHub as `spoil` makes it, `person` is told `words`, and has what they had. */
async function fails(what: string, spoil: () => void, ...words: string[]): Promise<void> {
  for (const shell of SHELLS) {
    release("0.1.0");
    spoil();
    const they = new Person();
    const before = they.sees(false);
    const { code, said } = await they.installs(shell);
    need(code === 1, `it ended with ${code}`);
    for (const word of [...words, "Nothing was changed."]) {
      need(said.includes(word), `it doesn't say: ${word}`);
    }
    need(they.sees(false) === before, "something is left in the home folder");
  }
  ok(`nothing changed, and nothing left: ${what}`);
}

// ---- The trials

/** A person who has a Bazhen of each kind, to see that none is run. */
const furnished = () => {
  const they = new Person();
  they.hasBazhen(join(they.bin, "bazhen"));
  return they.hasBazhen(join(they.versions, "current/bazhen"));
};
const uname = (os: string, machine: string) =>
  `case "$1" in -s) echo ${os} ;; -m) echo ${machine} ;; esac`;
const libc = (version: string, bits: number) =>
  `case "$1" in GNU_LIBC_VERSION) echo "glibc ${version}" ;; LONG_BIT) echo ${bits} ;; esac`;
const linked = (from: string, to: string) => {
  mkdirSync(dirname(from), { recursive: true });
  symlinkSync(to, from);
};
const newestIs = (version: unknown) => () =>
  answers.set(LATEST, file(JSON.stringify({ ...latest(""), version })));

const names = (version: string) => `The files of Bazhen ${version} can't be got from GitHub.`;
const linux = () => furnished().has("uname", uname("Linux", "x86_64"));
/** A Bazhen in `its` beside the person's bin, which a link there leads to. */
const onPath = (its: string) => () => {
  const they = new Person();
  const real = join(they.at, its, "bazhen");
  linked(join(they.bin, "bazhen"), real);
  return they.hasBazhen(real);
};

async function refusals(): Promise<void> {
  release("0.1.0");
  for (const mark of [
    "BAZHEN_AGENT_ID",
    "CLAUDECODE",
    "CODEX_THREAD_ID",
    "OPENCODE_TERMINAL",
    "AI_AGENT",
  ]) {
    const agent = () => {
      const they = furnished();
      they.env[mark] = "1";
      return they;
    };
    await refuses(`an agent, by ${mark}`, agent, "Only the person can do that: ask them.");
  }
  await refuses("root", () => furnished().has("id", "echo 0"), "without sudo");
  await refuses(
    "no home folder",
    () => {
      const they = furnished();
      they.env["HOME"] = join(they.at, "nowhere");
      return they;
    },
    "isn't there",
  );
  await refuses(
    "an Intel Mac",
    () => furnished().has("uname", uname("Darwin", "x86_64")).has("sysctl", "exit 1"),
    "Apple silicon",
  );
  await refuses(
    "another processor",
    () => furnished().has("uname", uname("Linux", "riscv64")),
    "no release of Bazhen for this kind of computer: Linux riscv64",
  );
  await refuses("a Linux without glibc", () => linux().has("getconf", "exit 1"), "with glibc");
  await refuses("no getconf", () => linux().lacks("getconf"), "can't tell which C library");
  await refuses(
    "a glibc too old",
    () => linux().has("getconf", libc("2.33", 64)),
    "This system has glibc 2.33.",
  );
  await refuses(
    "a 32-bit Linux",
    () => linux().has("getconf", libc("2.34", 32)),
    "a 64-bit system",
  );
  for (const tool of ["curl", "tar", "gzip"]) {
    await refuses(
      `no ${tool}`,
      () => furnished().lacks(tool),
      `This needs ${tool}, which isn't here.`,
    );
  }
  await refuses(
    "no program for a checksum",
    () => furnished().lacks("sha256sum", "shasum"),
    "sha256sum or shasum",
  );
}

async function anothers(): Promise<void> {
  release("0.1.0");
  const byName = ["There is a Bazhen here already", "Nothing was installed.", ": bazhen update"];
  await refuses("Homebrew's", onPath("Cellar/bazhen/0.1.0/libexec"), ...byName);
  await refuses("npm's", onPath("lib/node_modules/bazhen/bin"), ...byName);
  await refuses(
    "Cargo's, not on the PATH",
    () => {
      const they = new Person();
      return they.hasBazhen(join(they.home, ".cargo/bin/bazhen"));
    },
    "Nothing was installed.",
    "/.cargo/bin/bazhen update",
  );
  await refuses(
    "one in a folder with a space",
    () => {
      const they = new Person(join(work, `a home ${people}`));
      return they.hasBazhen(join(they.home, ".cargo/bin/bazhen"));
    },
    "/.cargo/bin/bazhen' update",
  );
  await refuses(
    "one built from its source, linked as the README says",
    () => {
      const they = new Person();
      const checkout = join(they.home, "src/bazhen/target/release/bazhen");
      linked(join(they.home, ".local/bin/bazhen"), checkout);
      return they.hasBazhen(checkout);
    },
    "/src/bazhen. Nothing was installed.",
    "docs/upgrades.md#",
  );
  const brew = "/opt/homebrew/bin/bazhen";
  if (!isMac || !existsSync(dirname(brew)) || existsSync(brew)) {
    leftOut.push("Homebrew's, not on the PATH: only on a Mac with Homebrew");
    return;
  }
  try {
    const person = () => new Person().hasBazhen(brew);
    await refuses("Homebrew's, not on the PATH", person, `${brew} update`);
  } finally {
    rmSync(brew);
  }
}

/** Every beginning of the script but the whole of it, on a computer where any program it could run shows. */
async function halves(): Promise<void> {
  release("0.1.0");
  const end = script.lastIndexOf("main") + "main".length;
  need(script.slice(end) === "\n", "the script's last line isn't its call");
  for (const shell of SHELLS) {
    const they = new Person();
    const tools = "cat curl getconf grep gzip head id mktemp readlink rm sed sha256sum shasum";
    for (const tool of `${tools} sysctl tar tr uname bazhen`.split(" ")) {
      they.has(tool, `echo ${tool} >>'${started}'`);
    }
    they.path = [they.bin];
    rmSync(started, { force: true });
    asked = [];
    const before = they.sees(true);
    let next = 0;
    const some = async () => {
      while (next < end) {
        const length = next++;
        await they.runs(shell, script.slice(0, length));
        need(startedNow() === "", `cut after ${length} bytes it ran: ${startedNow()}`);
      }
    };
    await Promise.all(Array.from({ length: 6 }, some));
    need(they.sees(true) === before, "something in the home folder was changed");
    // The same way, whole: it does run them.
    await they.runs(shell, script.slice(0, end));
    need(startedNow() !== "", "the whole script ran nothing, so this shows nothing");
  }
  ok(`cut off after any of its ${end - 1} bytes it does nothing`);
}

async function wrong(): Promise<void> {
  const name = archiveOf("0.1.0");
  const [sums, archive] = [sumsOf("0.1.0"), addressOf("0.1.0")];
  const data = built("0.1.0");
  const half = data.subarray(0, data.length / 2);
  await fails("no release", () => answers.clear(), "latest.json couldn't be got");
  for (const version of [
    "",
    "../../x",
    "0.1",
    "0.1.0/..",
    "0.1.0-dev",
    "v0.1.0",
    1,
    "123456.0.0",
  ]) {
    await fails(
      `the version ${JSON.stringify(version)}`,
      newestIs(version),
      "doesn't say its version",
    );
  }
  await fails("a newest version that has no release", newestIs("0.9.0"), names("0.9.0"));
  await fails(
    "no checksums",
    () => answers.delete(sums),
    "SHA256SUMS couldn't be got",
    names("0.1.0"),
  );
  const lines = {
    "of others alone": `${sum(data)}  bazhen-0.1.0-another.tar.gz\n`,
    "that aren't sums": `${"x".repeat(64)}  ${name}\n`,
    "that is empty": "",
  };
  for (const [what, text] of Object.entries(lines)) {
    await fails(`checksums ${what}`, () => answers.set(sums, file(text)), "doesn't say what");
  }
  const twice = `${sum(data)}  ${name}\n${"0".repeat(64)}  ${name}\n`;
  await fails("two sums for one file", () => answers.set(sums, file(twice)), "came damaged");
  await fails("no archive", () => answers.delete(archive), `${name} couldn't be got`);
  await fails("a wrong checksum", () => answers.set(archive, file("another")), "came damaged");
  await fails("half an archive", () => answers.set(archive, file(half)), "came damaged");
  const summed = (it: Buffer) => () =>
    answers.set(archive, file(it)).set(sums, file(`${sum(it)}  ${name}\n`));
  await fails("half an archive that has its sum", summed(half), "couldn't be unpacked");
  await fails("a connection that ends", () => answers.set(archive, { is: "cut", data }), name);
  for (const [what, path] of Object.entries({ latest: LATEST, sums, archive })) {
    await fails(`${what} by http`, () => answers.set(path, { is: "http" }), 'Protocol "http"');
  }
  const other = `#!/bin/sh\necho "bazhen 0.2.0"\n`;
  const its = { name: `bazhen-0.1.0-${system}/bazhen`, mode: 0o755, data: Buffer.from(other) };
  await fails("another version in it", summed(gzipSync(tarred([its], 0))), "doesn't run on this");
}

/** Where the person's own folders are in the way, or the version of what is there. */
async function unusable(): Promise<void> {
  for (const shell of SHELLS) {
    release("0.1.0");
    const they = new Person();
    chmodSync(they.home, 0o500);
    const { code, said } = await they.installs(shell);
    need(
      code === 1 && said.includes("can't be written. Nothing was changed."),
      "it doesn't say so",
    );

    const own = new Person();
    mkdirSync(join(own.versions, "0.1.0-dev"), { recursive: true });
    symlinkSync("0.1.0-dev", join(own.versions, "current"));
    const before = own.sees(true);
    const kept = await own.installs(shell);
    need(kept.code === 1 && kept.said.includes("is no release"), "it doesn't say so");
    need(own.sees(true) === before && asked.join() === LATEST, "it did more than to say so");
  }
  ok("a home folder that can't be written");
  ok("a damaged one that is no release is left as it is");
}

const none = (they: Person) =>
  readdirSync(they.home).every((name) => !name.startsWith("bazhen-install"));

async function fresh(): Promise<void> {
  for (const [at, shell] of SHELLS.entries()) {
    release("0.1.0");
    // As a release may write it, and one to come, with a `version` of something else before it and after.
    const [before, after] = [{ oldversion: "9.9.8" }, { beta: { version: "9.9.9" } }];
    const text = JSON.stringify({ ...before, ...latest("0.1.0"), ...after }, null, 2);
    answers.set(LATEST, file(at === 0 ? text : text.replaceAll("\n", "")));
    const they = new Person();
    const isOnPath = at === 0;
    if (isOnPath) they.path.push(join(they.home, ".local/bin"));
    const { code, said } = await they.installs(shell);
    need(code === 0, "it wasn't installed");
    need(
      asked.join(" ") === [LATEST, sumsOf("0.1.0"), addressOf("0.1.0")].join(" "),
      "it asked more",
    );
    need(none(they), "its folder is left");
    need(readdirSync(they.home).join() === ".local", "there is more in the home folder");
    need(
      said.includes("Bazhen 0.1.0 is in ~/.local/share/bazhen-versions"),
      "it doesn't say where",
    );
    need(said.includes("isn't on your PATH") !== isOnPath, "it is wrong about the PATH");
    const name = isOnPath ? "bazhen" : "~/.local/share/bazhen-versions/current/bazhen";
    const service = `To start Bazhen with this computer: ${name} service install`;
    need(said.includes(service) === existsSync("/run/systemd/system"), "it is wrong about systemd");

    const app = bazhenHere(they.home, join(they.at, "no-resources"), "0.1.0").installed();
    need(app !== null, "the desktop app would offer to set Bazhen up");
    await they.bazhen("start");
    need((await they.bazhen("status")).startsWith("bazhen 0.1.0 "), "0.1.0 doesn't run");

    const had = they.sees(false, they.versions);
    const again = await they.installs(shell);
    need(again.code === 0 && again.said.includes("0.1.0 is here already."), "it doesn't say so");
    need(asked.join() === LATEST, "it got what is here already");
    need(they.sees(false, they.versions) === had, "the second time changed something");
    await they.bazhen("stop");

    const stopped = await they.installs(shell);
    need(stopped.said.includes("To start it: "), "it doesn't say how to start it");
    for (const damage of [
      () => truncateSync(join(they.versions, "0.1.0/bazhen-daemon"), 1000),
      () => rmSync(join(they.versions, "0.1.0/bazhen")),
    ]) {
      damage();
      const mended = await they.installs(shell);
      need(mended.code === 0 && mended.said.includes("is put right"), "it wasn't mended");
      need(!mended.said.includes("service install"), "it speaks of the service again");
      need(none(they), "its folder is left");
      need((await they.bazhen("install")).includes("is here already"), "it isn't whole");
    }
  }
  ok("installed where nothing was, found by the desktop app, and started");
  ok("a second time says that it is here already, and gets nothing");
  ok("a damaged install is mended");

  const intel = new Person().has(
    "uname",
    'case "$1" in -s) echo Darwin ;; -m) echo x86_64 ;; esac',
  );
  await intel.has("sysctl", "echo 1").installs(SHELLS[0] ?? []);
  need(asked.includes(sumsOf("0.1.0")), "a terminal under Rosetta was taken for an Intel Mac");
  ok("a terminal under Rosetta is no Intel Mac");
}

async function interrupted(): Promise<void> {
  for (const shell of SHELLS) {
    release("0.1.0");
    const reader = new Person();
    const piped = join(reader.at, "install.sh");
    writeFileSync(piped, script);
    await reader.runs(["/bin/sh", "-c", `${shell.join(" ")} <'${piped}' | :`], "");
    need(asked.includes(sumsOf("0.1.0")), "it ended too early to show anything");
    need(readdirSync(reader.home).length === 0, "something is left as nobody reads what it says");

    release("0.1.0");
    const isOnItsWay = new Promise<void>((halfway) => {
      answers.set(addressOf("0.1.0"), { is: "stalled", data: built("0.1.0"), halfway });
    });
    const they = new Person();
    // Ctrl+C.
    const { code } = await they.installsInTerminal(shell, isOnItsWay, "\u0003");
    need(code !== 0, "it went on");
    need(asked.includes(sumsOf("0.1.0")), "it was interrupted too early to show anything");
    const left = readdirSync(they.home, { recursive: true, encoding: "utf8" });
    need(left.length === 0, `left: ${left.join(", ")}`);
  }
  ok("Ctrl+C leaves nothing, nor does a reader that goes away");
}

async function versions(): Promise<void> {
  for (const shell of SHELLS) {
    release("0.1.0");
    const they = new Person();
    const isOnPath = shell === SHELLS[0];
    if (isOnPath) they.path.push(join(they.home, ".local/bin"));
    await they.installs(shell);
    await they.bazhen("start");
    release("0.2.0");
    const before = they.sees(false, they.versions);
    const told = await they.installs(shell);
    need(told.code === 0, "it ended as if it had failed");
    need(
      told.said.includes("Bazhen 0.1.0 is here, and the newest release is 0.2.0."),
      "it isn't told",
    );
    const name = isOnPath ? "bazhen" : "~/.local/share/bazhen-versions/current/bazhen";
    need(told.said.includes(`To update it: ${name} update\n`), "it doesn't say how");
    need(they.sees(false, they.versions) === before, "it did more than to say so");

    const updated = await they.installsInTerminal(shell, "Restart now?", "y\n");
    need(updated.code === 0, "it wasn't updated");
    need((await they.bazhen("status")).startsWith("bazhen 0.2.0 "), "0.2.0 doesn't run");

    release("0.1.0");
    const newer = await they.installsInTerminal(shell, "never said", "");
    need(newer.said.includes("Bazhen 0.2.0 is the newest."), "it isn't left as it is");
    need((await they.bazhen("status")).startsWith("bazhen 0.2.0 "), "0.2.0 doesn't run any more");
    await they.bazhen("stop");
  }
  ok("an older one, without a terminal: told what to type, and nothing changed");
  ok("an older one, in a terminal: `bazhen update`, which asks");
  ok("a newer one is left as it is");

  for (const shell of SHELLS) {
    release("0.2.0", "0.1.0");
    const they = new Person();
    await they.installs(shell);
    await they.bazhen("start");
    await they.bazhen("stop");
    release("0.1.0", "0.2.0");
    for (const damage of [
      () => appendFileSync(join(they.versions, "0.2.0/bazhen-daemon"), "x"),
      () => rmSync(join(they.versions, "0.2.0/bazhen")),
    ]) {
      damage();
      const mended = await they.installs(shell);
      need(mended.said.includes("0.2.0 was damaged and is put right."), "it wasn't mended");
      need(readlinkSync(join(they.versions, "current")) === "0.2.0", "another one took its place");
      await they.bazhen("start");
      await they.bazhen("stop");
    }

    release("0.1.0", "0.2.0");
    const older = new Person();
    await older.installs(shell);
    release("0.2.0", "0.1.0");
    chmodSync(join(older.home, ".local/bin"), 0o500);
    const told = await older.installs(shell);
    need(told.code === 0 && told.said.includes("the newest release is 0.2.0."), "it isn't told");
    need(readlinkSync(join(older.versions, "current")) === "0.1.0", "it was overtaken unasked");
  }
  ok("a damaged one that is newer than the newest release is mended, and starts");
  ok("an older one is never overtaken, also where its command can't be written");

  release("0.1.0");
  const they = new Person();
  await they.installs(SHELLS[0] ?? []);
  await they.bazhen("start");
  release("0.2.0");
  await they.bazhen("update", "--yes");
  need((await they.bazhen("status")).startsWith("bazhen 0.2.0 "), "0.2.0 doesn't run");
  await they.bazhen("stop");
  ok("`bazhen update` goes on from what it installed");
}

/** On a disk that is full as the archive comes, as it is unpacked, or as its files are put in place. */
async function full(disk: string): Promise<void> {
  const archive = built("0.1.0").length;
  const unpacked = gunzipSync(built("0.1.0")).length;
  const MB = 1024 * 1024;
  for (const [what, room, words] of [
    ["the archive", archive / 2, "is the disk full?"],
    ["the unpacked files", archive + unpacked / 2, "couldn't be unpacked"],
    ["the installed files", archive + unpacked + 4 * MB, "the disk is full"],
  ] as const) {
    for (const shell of SHELLS) {
      release("0.1.0");
      const home = mkdtempSync(join(disk, "home."));
      const they = new Person(home);
      const filler = join(disk, "filler");
      const { bavail, bsize } = statfsSync(disk);
      need(bavail * bsize > room, `the small disk has no ${room} bytes`);
      writeFileSync(filler, Buffer.alloc(Math.floor(bavail * bsize - room)));
      const { code, said } = await they.installs(shell);
      need(code !== 0 && said.includes(words), `it doesn't say: ${words}`);
      const left = readdirSync(home, { recursive: true, encoding: "utf8" }).filter(
        (name) => lstatSync(join(home, name)).isFile() && basename(name) !== ".lock",
      );
      need(left.length === 0, `left: ${left.join(", ")}`);
      rmSync(filler);
      need((await they.installs(shell)).code === 0, "with room again it isn't installed");
      rmSync(home, { recursive: true });
    }
    ok(`a disk with no room for ${what}`);
  }
}

try {
  need(archives.includes(archiveOf("0.1.0")), `${folder} has no archive of 0.1.0`);
  await refusals();
  await anothers();
  await halves();
  await wrong();
  await unusable();
  await fresh();
  await interrupted();
  if (hasTwo) await versions();
  else leftOut.push("from one version to another: only one was built");
  if (small === undefined) leftOut.push("a full disk: no small disk was given");
  else await full(small);
} finally {
  server.close();
  const summary = process.env["GITHUB_STEP_SUMMARY"];
  if (summary !== undefined) {
    const rows = [
      ...passed.map((row) => `- ${row}`),
      ...leftOut.map((row) => `- not here: ${row}`),
    ];
    appendFileSync(summary, `### The install script, for ${system}\n\n${rows.join("\n")}\n`);
  }
}
for (const row of leftOut) console.log(`not here: ${row}`);
