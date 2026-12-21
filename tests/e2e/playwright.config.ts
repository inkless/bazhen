import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, devices } from "@playwright/test";
import { agentHomes, loginEnv } from "../support/agent-env.ts";
import { programsOnPath } from "../support/programs.ts";
import { callerPath, chooseRun, chooseTimeLimit, workDir } from "./env.ts";
import { requireDisposableHost, runCommand } from "./support/testkit.ts";
import {
  appOrigin,
  e2eDaemons,
  portVariable,
  RUNTIMES,
  webOrigin,
  type E2eDaemon,
} from "./daemons.ts";
import type { DaemonOptions } from "./page.ts";
import { storageState } from "./pairing.ts";

requireDisposableHost();

await chooseRun(
  RUNTIMES.flatMap((runtime) => [
    portVariable(runtime, "DAEMON"),
    portVariable(runtime, "WEB"),
    portVariable(runtime, "APP"),
  ]),
);

// Where the page launches agents: the real Claude Code, pinned in this package, started with no
// prompt and no way to reach a model.
const claudeBin = fileURLToPath(new URL("node_modules/.bin", import.meta.url));

/**
 * What one daemon and its dev servers run with. Its config names its runtime, so it doesn't depend
 * on the default.
 */
function daemonEnv({
  runtime,
  home,
  daemonPort,
  webPort,
  appPort,
}: E2eDaemon): Record<string, string> {
  // Private, as a daemon's home is.
  mkdirSync(home, { recursive: true, mode: 0o700 });
  mkdirSync(join(home, "config"), { recursive: true });
  writeFileSync(join(home, "config", "config.toml"), `[runtime]\ndefault = "${runtime}"\n`);
  return {
    ...loginEnv(),
    BAZHEN_HOME: home,
    BAZHEN_PORT: String(daemonPort),
    BAZHEN_WEB_PORT: String(webPort),
    BAZHEN_APP_PORT: String(appPort),
    // With no external origin, "auto" asks no browser to pair; the suite pairs, as a phone would.
    BAZHEN_PAIRING: "always",
    // A `claude` that runs a program a spec queued as the next agent, or else Claude Code.
    PATH: `${programsOnPath(home, join(claudeBin, "claude"))}:${claudeBin}:${callerPath()}`,
    ...agentHomes(home, workDir()),
  };
}

/** The daemon's release build, which `make test-e2e` builds first. */
const daemonCommand = fileURLToPath(new URL("../../target/release/bazhen-daemon", import.meta.url));

const daemons = e2eDaemons();

export default defineConfig<object, DaemonOptions>({
  testDir: ".",
  testMatch: "*.spec.ts",
  // The gallery's stories need no daemon, and gallery.config.ts runs every test of theirs in the
  // renderer their screenshots are compared in.
  testIgnore: "gallery.spec.ts",
  workers: 1,
  // Ends a hung run with a report before the CI step's own limit ends the job: what the step's
  // deadline leaves once the builds are done, less the teardown's reserve.
  globalTimeout: chooseTimeLimit(),
  // `list` streams each test as it starts and ends; the report and traces are what CI uploads.
  reporter: [["list"], ["html", { open: "never" }], ["./support/shard-reporter.ts"]],
  globalSetup: "./global-setup.ts",
  globalTeardown: "./global-teardown.ts",
  // Each project is named for its runtime, which is how a spec finds its daemon.
  projects: daemons.map((daemon) => ({
    name: daemon.runtime,
    use: {
      ...devices["Desktop Chrome"],
      trace: "retain-on-failure",
      screenshot: "only-on-failure",
      baseURL: webOrigin(daemon),
      storageState: storageState(daemon.home),
      home: daemon.home,
    },
  })),
  webServer: daemons.flatMap((daemon) => {
    const env = daemonEnv(daemon);
    return [
      {
        command: runCommand(env, [daemonCommand]),
        port: daemon.daemonPort,
        reuseExistingServer: false,
      },
      {
        command: runCommand(env, ["make", "-C", "../..", "web-dev"]),
        url: webOrigin(daemon),
        reuseExistingServer: false,
      },
      {
        command: runCommand(env, ["make", "-C", "../..", "web-app-dev"]),
        url: appOrigin(daemon),
        reuseExistingServer: false,
      },
    ];
  }),
});
