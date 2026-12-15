import { mkdirSync, mkdtempSync, realpathSync } from "node:fs";
import { createServer, type Server } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { runTimeLimit } from "../../scripts/e2e-time-limit.ts";

// The run's settings, the one module that reads or writes the environment. Playwright evaluates
// its config again in each worker, and the workers inherit what the first evaluation chose
// through the environment instead of choosing again.

const env = process.env;

/** A setting the config chose for the run; throws if it hasn't. */
export function setting(name: string): string {
  const value = env[name];
  if (value === undefined || value === "") throw new Error(`${name} is unset`);
  return value;
}

/** The run's own directory: each daemon's home and the agents' work directory are under it. */
export const runRoot = () => setting("BZ_E2E_ROOT");

/** Where the page launches agents and opens shells, as its real path. */
export const workDir = () => setting("BZ_E2E_WORK");

function listen(): Promise<Server> {
  return new Promise((resolve, reject) => {
    const server = createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
}

// Every listener stays open until all ports are known, so the OS can't hand out one port twice.
async function freePorts(count: number): Promise<number[]> {
  const servers = await Promise.all(Array.from({ length: count }, listen));
  const ports = servers.map((server) => {
    const address = server.address();
    if (typeof address !== "object" || address === null) throw new Error("no port");
    return address.port;
  });
  await Promise.all(
    servers.map((server) => new Promise<void>((resolve) => server.close(() => resolve()))),
  );
  return ports;
}

/**
 * Chooses the run's settings unless an earlier evaluation did: a free port for each of
 * `portNames`, so parallel worktrees can run at once, the run's directory and its work directory,
 * and a tmux socket directory of the run's own, outside any tmux client, which any tmux command an
 * agent runs lands in. That one is short and under /tmp, for sun_path's limit.
 */
export async function chooseRun(portNames: readonly string[]): Promise<void> {
  const unchosen = portNames.filter((name) => !env[name]);
  if (unchosen.length > 0) {
    const ports = await freePorts(unchosen.length);
    unchosen.forEach((name, i) => (env[name] = String(ports[i])));
  }
  env["BZ_E2E_ROOT"] ||= mkdtempSync(join(tmpdir(), "bz-e2e-"));
  env["BZ_E2E_TMUX_TMPDIR"] ||= mkdtempSync("/tmp/bz-tmux-");
  env["TMUX_TMPDIR"] = env["BZ_E2E_TMUX_TMPDIR"];
  delete env["TMUX"];
  delete env["TMUX_PANE"];
  const work = join(runRoot(), "work");
  mkdirSync(work, { recursive: true });
  env["BZ_E2E_WORK"] = realpathSync(work);
}

/** The `PATH` the run was started with, which the daemon's ends with. */
export const callerPath = (): string => env["PATH"] ?? "";

/** The run's tmux socket directory, if the config chose one. */
export const tmuxDir = (): string | undefined => env["BZ_E2E_TMUX_TMPDIR"] || undefined;

/** The run's directory, if the config chose one. */
export const chosenRoot = (): string | undefined => env["BZ_E2E_ROOT"] || undefined;

/**
 * Playwright's time limit for the run, from the deadline whatever started it set (CI's e2e step
 * sets one from its own limit, in seconds since the epoch). The first evaluation chooses it:
 * a worker evaluates the config again later, nearer the deadline.
 */
export function chooseTimeLimit(): number {
  const limit = runTimeLimit(
    {
      chosen: env["BZ_E2E_TIME_LIMIT"] || undefined,
      deadline: env["BZ_E2E_DEADLINE"] || undefined,
      onActions: env["GITHUB_ACTIONS"] === "true",
    },
    Date.now(),
  );
  env["BZ_E2E_TIME_LIMIT"] = String(limit);
  return limit;
}
