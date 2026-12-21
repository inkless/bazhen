import { execFileSync, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

/** `word` quoted for sh, as one word. */
const shellWord = (word: string) => `'${word.replaceAll("'", "'\\''")}'`;

// The one module that starts a process: the testkit, which does the suite's process work. Each
// start is synchronous and has no timeout, so it hands back no child to signal and signals none
// itself; the testkit bounds its own waits.

/** The testkit's release build, which `make test-e2e` builds first. */
export const TESTKIT = fileURLToPath(
  new URL("../../../target/release/bazhen-testkit", import.meta.url),
);

/**
 * Whether this host may run the suite: Linux, carrying root's disposable-host marker. Throws when
 * the testkit couldn't say, so a teardown never takes a missing kit for a host to leave alone.
 */
export function onDisposableHost(): boolean {
  const checked = spawnSync(TESTKIT, ["sandbox"], { stdio: "ignore" });
  if (checked.error !== undefined) throw checked.error;
  if (checked.status === 0 || checked.status === 2) return checked.status === 0;
  throw new Error(`${TESTKIT} sandbox ended with ${checked.status ?? checked.signal}`);
}

/** Throws the testkit's refusal unless this host may run the suite; first in the config. */
export function requireDisposableHost(): void {
  const checked = spawnSync(TESTKIT, ["sandbox"], { encoding: "utf8" });
  if (checked.status === 0) return;
  const why =
    checked.error === undefined
      ? checked.stderr.trim()
      : `no testkit at ${TESTKIT}: run make test-e2e, which builds it (${checked.error.message})`;
  console.error(`\n${why}\n`);
  throw new Error(why);
}

/**
 * Stops the daemon on each of `homes` over its socket, then closes every terminal they left by
 * its holder's protocol; throws, once every step has been tried, if anything was left running.
 */
export function teardown(homes: readonly string[]): void {
  execFileSync(TESTKIT, ["teardown", ...homes], { stdio: "inherit" });
}

/** `env` as the testkit's `NAME=VALUE` words. */
const assignments = (env: Record<string, string>) =>
  Object.entries(env).map(([name, value]) => `${name}=${value}`);

/** Stops the daemon on each of `homes` over its socket, as `bazhen stop` does; holders run on. */
export function stopDaemons(homes: readonly string[]): void {
  execFileSync(TESTKIT, ["stop", ...homes], { stdio: "inherit" });
}

/**
 * Runs `argv` with exactly `env` and waits for it to end: for a program that leaves what it starts
 * running on its own, as `bazhen-daemon start` does.
 */
export function runToEnd(env: Record<string, string>, argv: readonly string[]): void {
  execFileSync(TESTKIT, ["run", ...assignments(env), "--", ...argv], { stdio: "inherit" });
}

/**
 * A webServer command: the testkit starts `argv` with exactly `env`. Playwright merges its own
 * whole environment into a command's, so this is what keeps a real model credential or provider
 * switch from the daemon and the agents it launches.
 */
export const runCommand = (env: Record<string, string>, argv: readonly string[]): string =>
  [TESTKIT, "run", ...assignments(env), "--", ...argv].map(shellWord).join(" ");
