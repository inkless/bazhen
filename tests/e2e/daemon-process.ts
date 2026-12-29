import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { agentHomes, loginEnv } from "../support/agent-env.ts";
import { programsOnPath } from "../support/programs.ts";
import { callerPath, workDir } from "./env.ts";
import type { Runtime } from "./daemons.ts";
import { runToEnd, stopDaemons } from "./support/testkit.ts";

// Where the page launches agents: the real Claude Code, pinned in this package, started with no
// prompt and no way to reach a model but one a test gives.
const claudeBin = fileURLToPath(new URL("node_modules/.bin", import.meta.url));

/** The daemon's release build, which `make test-e2e` builds first. */
export const daemonCommand = fileURLToPath(
  new URL("../../target/release/bazhen-daemon", import.meta.url),
);

/** What a daemon's environment is made from: its home, its runtime and the ports it serves. */
export interface DaemonSetup {
  readonly runtime: Runtime;
  readonly home: string;
  readonly daemonPort: number;
  readonly appPort: number;
  /** What its config.toml holds after its runtime. */
  readonly config?: string;
  /** A model for its Claude Codes, which otherwise reach none. */
  readonly anthropic?: string;
  /** The folder its agents trust: where they work, unless it says another. */
  readonly trusted?: string;
  /** The `PATH` a new terminal has, in place of one with the agents' programs on it. */
  readonly path?: string;
}

/**
 * What one daemon and its dev server run with. Its config names its runtime, so it doesn't depend
 * on the default.
 */
export function daemonEnv({
  runtime,
  home,
  daemonPort,
  appPort,
  config = "",
  anthropic,
  trusted = workDir(),
  path,
}: DaemonSetup): Record<string, string> {
  // Private, as a daemon's home is.
  mkdirSync(home, { recursive: true, mode: 0o700 });
  mkdirSync(join(home, "config"), { recursive: true });
  writeFileSync(
    join(home, "config", "config.toml"),
    `[runtime]\ndefault = "${runtime}"\n${config}`,
  );
  return {
    ...loginEnv(),
    BAZHEN_HOME: home,
    BAZHEN_PORT: String(daemonPort),
    BAZHEN_WEB_PORT: String(appPort),
    // A `claude` that runs a program a spec queued as the next agent, or else Claude Code.
    PATH: path ?? `${programsOnPath(home, join(claudeBin, "claude"))}:${claudeBin}:${callerPath()}`,
    ...agentHomes(home, trusted, { anthropic }),
  };
}

/** `text` quoted for sh, as one word. */
const word = (text: string) => `'${text.replaceAll("'", `'\\''`)}'`;

/**
 * A login shell whose login files set `env`, as `bazhen start` asks one what a new terminal has:
 * asked to run a command it does, and else it is the shell `env` names.
 */
function loginShell(home: string, env: Record<string, string>): string {
  const shell = join(home, "login-shell");
  const lines = Object.entries(env).map(([name, value]) => `export ${name}=${word(value)}`);
  writeFileSync(
    shell,
    [
      "#!/bin/sh",
      'if [ "$3" = -c ]; then',
      ...lines,
      'exec /bin/sh -c "$4"',
      "fi",
      `exec ${word(env["SHELL"] ?? "/bin/sh")} "$@"`,
      "",
    ].join("\n"),
  );
  chmodSync(shell, 0o755);
  return shell;
}

/**
 * Starts the daemon `setup` describes as `bazhen start` does, in a session of its own, and returns
 * once it answers; at once if it already does. Global teardown stops it with the run's others.
 */
export const startDaemon = (setup: DaemonSetup) => {
  const env = daemonEnv(setup);
  runToEnd({ ...env, SHELL: loginShell(setup.home, env) }, [daemonCommand, "start"]);
};

/** Has a new terminal open with what `setup` describes from now on, its daemon running on. */
export const changeTerminals = (setup: DaemonSetup) => {
  loginShell(setup.home, daemonEnv(setup));
};

/** Stops the daemon `setup` describes over its socket, as `bazhen stop` does. */
export const stopDaemon = (setup: DaemonSetup) => stopDaemons([setup.home]);
