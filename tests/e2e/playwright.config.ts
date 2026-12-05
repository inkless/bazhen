import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, devices } from "@playwright/test";
import { agentHomes, loginEnv } from "../support/agent-env.ts";
import { programsOnPath } from "../support/programs.ts";
import { callerPath, chooseRun, workDir } from "./env.ts";
import { requireDisposableHost, runCommand } from "./support/testkit.ts";
import { e2eDaemons, portVariable, RUNTIMES, webOrigin, type E2eDaemon } from "./daemons.ts";
import type { DaemonOptions } from "./page.ts";
import { storageState } from "./pairing.ts";

requireDisposableHost();

await chooseRun(
  RUNTIMES.flatMap((runtime) => [portVariable(runtime, "DAEMON"), portVariable(runtime, "WEB")]),
);

// Where the page launches agents: the real Claude Code, pinned in this package, started with no
// prompt and no way to reach a model.
const claudeBin = fileURLToPath(new URL("node_modules/.bin", import.meta.url));

/**
 * What one daemon and its dev proxy run with. Its config names its runtime, so it doesn't depend
 * on the default.
 */
function daemonEnv({ runtime, home, daemonPort, webPort }: E2eDaemon): Record<string, string> {
  // Private, as a daemon's home is.
  mkdirSync(home, { recursive: true, mode: 0o700 });
  mkdirSync(join(home, "config"), { recursive: true });
  writeFileSync(join(home, "config", "config.toml"), `[runtime]\ndefault = "${runtime}"\n`);
  return {
    ...loginEnv(),
    BAZHEN_HOME: home,
    BAZHEN_PORT: String(daemonPort),
    BAZHEN_WEB_PORT: String(webPort),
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
  workers: 1,
  // Ends a hung run with a report before the CI step's 17-minute cap: the clock starts after the
  // ~1 minute of setup and ~4.5 of builds, so 10 leaves teardown 1.5 minutes. A normal run takes 5.
  globalTimeout: 10 * 60_000,
  // `list` streams each test as it starts and ends; the report and traces are what CI uploads.
  reporter: [["list"], ["html", { open: "never" }]],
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
        // The web client's dev target, which runs vite with V8's fast API calls off: on Node 26 a
        // multi-MB module's response can abort vite in Buffer.byteLength (nodejs/node#66870). The
        // flag goes once the Node pin carries the fix, nodejs/node#67136.
        command: runCommand(env, ["make", "-C", "../..", "web-dev"]),
        url: webOrigin(daemon),
        reuseExistingServer: false,
      },
    ];
  }),
});
