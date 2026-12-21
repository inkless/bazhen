import { join } from "node:path";
import { defineConfig, devices } from "@playwright/test";
import { daemonCommand, daemonEnv } from "./daemon-process.ts";
import { chooseRun, chooseTimeLimit } from "./env.ts";
import { requireDisposableHost, runCommand } from "./support/testkit.ts";
import {
  appOrigin,
  e2eDaemons,
  portVariable,
  RESTARTABLE_PORTS,
  restartableDaemon,
  RUNTIMES,
  webOrigin,
} from "./daemons.ts";
import type { DaemonOptions } from "./page.ts";
import { storageState } from "./pairing.ts";

requireDisposableHost();

await chooseRun(
  RUNTIMES.flatMap((runtime) => [
    portVariable(runtime, "DAEMON"),
    portVariable(runtime, "WEB"),
    portVariable(runtime, "APP"),
  ]).concat(Object.values(RESTARTABLE_PORTS)),
);

const daemons = e2eDaemons();
const restartable = restartableDaemon();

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
  webServer: daemons
    .flatMap((daemon) => {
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
    })
    .concat({
      // The restartable daemon's page, proxying to its port; the spec that owns it starts it.
      command: runCommand(
        { ...daemonEnv(restartable), BAZHEN_APP_CACHE_DIR: join(restartable.home, "vite") },
        ["make", "-C", "../..", "web-app-dev"],
      ),
      url: appOrigin(restartable),
      reuseExistingServer: false,
    }),
});
