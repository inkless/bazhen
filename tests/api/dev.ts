// `make dev` as a developer's terminal runs it: in a pty, stopped with Ctrl-C. Linux only, for
// /proc and util-linux `script`. It signals what make dev started, so it runs on a disposable host.

import type { ChildProcess } from "node:child_process";
import {
  existsSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  realpathSync,
  rmSync,
} from "node:fs";
import { createServer } from "node:net";
import { fileURLToPath } from "node:url";
import { stripVTControlCharacters } from "node:util";
import { signalGroup, spawnGroup } from "@bazhen/host-guard";
import { loginEnv } from "../support/agent-env.ts";

const repo = fileURLToPath(new URL("../..", import.meta.url));

/** A port free on loopback when asked. */
async function freePort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  await new Promise((resolve) => server.close(resolve));
  if (address === null || typeof address === "string") throw new Error("no port");
  return address.port;
}

/** The environment a login session would give a daemon on `home`. */
const homeEnv = (home: string): Record<string, string> => ({
  ...loginEnv(),
  PATH: process.env["PATH"] ?? "/usr/bin:/bin",
  BAZHEN_HOME: home,
});

/** Waits for a condition outside a test, where `expect.poll` can't run. */
async function waitUntil(condition: () => boolean, what: string, timeoutMs = 20_000) {
  for (const start = Date.now(); Date.now() - start < timeoutMs;) {
    if (condition()) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`timed out waiting for ${what}`);
}

/** Reads a /proc entry of a process that may exit at any moment; undefined once it has. */
const proc = <T>(read: () => T): T | undefined => {
  try {
    return read();
  } catch {
    return undefined;
  }
};

const link = (path: string) => proc(() => readlinkSync(path));

/** A process's parent, group and its terminal's foreground group, from /proc/<pid>/stat. */
function stat(pid: number): { ppid: number; pgrp: number; tpgid: number } | undefined {
  return proc(() => {
    // The command name is in parentheses and may hold spaces; the fields after it are fixed.
    const text = readFileSync(`/proc/${pid}/stat`, "utf8");
    const f = text.slice(text.lastIndexOf(")") + 2).split(" ");
    return { ppid: Number(f[1]), pgrp: Number(f[2]), tpgid: Number(f[5]) };
  });
}

/** Every process below `root`. */
function descendants(root: number): number[] {
  const all = readdirSync("/proc")
    .filter((d) => /^\d+$/.test(d))
    .map((d) => ({ pid: Number(d), ppid: stat(Number(d))?.ppid }));
  const found: number[] = [];
  for (let frontier = [root]; frontier.length > 0;) {
    const parents = frontier;
    frontier = all
      .filter((p) => p.ppid !== undefined && parents.includes(p.ppid))
      .map((p) => p.pid);
    found.push(...frontier);
  }
  return found;
}

/** What `pids` read as their input, each once. */
const inputsOf = (pids: number[]) => [
  ...new Set(pids.map((pid) => link(`/proc/${pid}/fd/0`) ?? `${pid} (exited)`)),
];

const commandLine = (pid: number) =>
  proc(() => readFileSync(`/proc/${pid}/cmdline`, "utf8").replaceAll("\0", " ").trim());

/**
 * `make dev` on a fresh home and free ports, in the pty of a `script` that leads a process
 * group of this run's own. Ctrl-C goes in through `script`'s stdin, as a key would.
 */
export class DevRun {
  private readonly home: string;
  private readonly script: ChildProcess;
  private output = "";
  private exited = false;
  /** What `script -e` reports: make's exit status, or 128 + the signal that ended it. */
  private status: number | null = null;
  /** Everything the run started, kept so `stop` can wait for processes reparented away. */
  private readonly seen = new Set<number>();

  private constructor(home: string, script: ChildProcess) {
    this.home = home;
    this.script = script;
    script.stdout?.on("data", (d: Buffer) => (this.output += d.toString()));
    script.on("exit", (code) => {
      this.status = code;
      this.exited = true;
    });
  }

  /** Started, once the daemon listens and vite is ready. */
  static async start(): Promise<DevRun> {
    const home = realpathSync(mkdtempSync("/tmp/bz-dev-"));
    const env = {
      ...homeEnv(home),
      TERM: "xterm-256color",
      BAZHEN_PORT: String(await freePort()),
      BAZHEN_WEB_PORT: String(await freePort()),
    };
    // `exec`, so the status is make's: a non-interactive sh left in between dies of the Ctrl-C.
    const script = spawnGroup("script", ["-qefc", "exec make dev", "/dev/null"], {
      cwd: repo,
      env,
      stdio: "pipe",
    });
    const run = new DevRun(home, script);
    try {
      await waitUntil(
        () => {
          run.record();
          return run.exited || (run.text.includes("listening on") && run.text.includes("ready in"));
        },
        "make dev to start",
        90_000,
      );
      if (run.exited) throw new Error(`make dev exited at start:\n${run.text}`);
    } catch (err) {
      await run.stop();
      throw err;
    }
    return run;
  }

  /** What the pty showed, without escape sequences. */
  get text(): string {
    return stripVTControlCharacters(this.output);
  }

  /**
   * Each app's processes, by app: the daemon's binary and vite's node. The make that runs both is
   * left out: it reads nothing, and holds the terminal it was given.
   */
  apps(): { daemon: number[]; web: number[] } {
    const below = this.record();
    const of = (program: string, marker?: string) =>
      below.filter((pid) => {
        const line = commandLine(pid);
        const ran = line?.split(" ")[0]?.endsWith(program) === true;
        return ran && (marker === undefined || line.includes(marker));
      });
    return { daemon: of("target/release/bazhen-daemon"), web: of("node", "vite/bin/vite.js") };
  }

  /** What each app's processes read as their input, by app. */
  appInputs(): { daemon: string[]; web: string[] } {
    const { daemon, web } = this.apps();
    return { daemon: inputsOf(daemon), web: inputsOf(web) };
  }

  /**
   * The command lines of `pids` still running once they have all ended or `timeoutMs` has passed:
   * none, when they end in time.
   */
  static async survivors(pids: number[], timeoutMs = 10_000): Promise<string[]> {
    const alive = () => pids.filter((pid) => existsSync(`/proc/${pid}`));
    for (const start = Date.now(); alive().length > 0 && Date.now() - start < timeoutMs;) {
      await new Promise((r) => setTimeout(r, 100));
    }
    return alive().map((pid) => commandLine(pid) ?? `${pid} (exited)`);
  }

  private record(): number[] {
    const pid = this.script.pid;
    const below = pid === undefined ? [] : descendants(pid);
    for (const p of below) this.seen.add(p);
    return below;
  }

  /**
   * The command lines of the processes under `make dev` that hold its terminal on stdin,
   * stdout or stderr from outside the foreground process group, which the shell doesn't wait for.
   */
  backgroundHolders(): string[] {
    const [make, ...rest] = this.record();
    const terminal = make === undefined ? undefined : link(`/proc/${make}/fd/0`);
    return rest
      .filter((pid) => {
        const s = stat(pid);
        const holds = [0, 1, 2].some((fd) => link(`/proc/${pid}/fd/${fd}`) === terminal);
        return holds && s !== undefined && s.pgrp !== s.tpgid;
      })
      .map((pid) => commandLine(pid) ?? `${pid} (exited)`);
  }

  /** Presses Ctrl-C and waits for `make dev` to end; its exit status. */
  async interrupt(): Promise<number | null> {
    this.record();
    this.script.stdin?.write("\x03");
    await waitUntil(() => this.exited, "make dev to exit", 30_000);
    return this.status;
  }

  /**
   * Ends the whole tree, then removes the home. Killing `script` closes the pty, whose hangup
   * ends make and the apps, which run in the terminal's foreground process group with it. Nothing
   * is removed until every process the run started has gone.
   */
  async stop(): Promise<void> {
    this.record();
    if (!this.exited) signalGroup(this.script, "SIGKILL");
    await waitUntil(
      () => [...this.seen].every((pid) => !existsSync(`/proc/${pid}`)),
      "every process of make dev to exit",
      20_000,
    );
    rmSync(this.home, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  }
}
