// Vitest globalSetup for every project: the tests start only inside a capped run, which the
// make targets and `make capped` give them, so a test that runs away dies alone
// (docs/standards/testing.md § Memory and time caps).

import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

// capped's runner script: inside a run it starts that run's own capped, without a build.
const RUNNER = fileURLToPath(new URL("../../scripts/capped-runner.sh", import.meta.url));

/**
 * Why this process isn't inside a capped run, as `capped --enclosed` judges it, or undefined when
 * it is. Anything but its exit 0, a runner that can't start included, is a refusal.
 */
function cappedRunRefusal(): string | undefined {
  const asked = spawnSync(RUNNER, ["--enclosed"], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  if (asked.status === 0) return undefined;
  // Its last line: a runner with no run's mark may build capped first, and print the build.
  const said = asked.stderr.trim().split("\n").at(-1) ?? "";
  if (said !== "") return said;
  return asked.error === undefined
    ? `capped --enclosed ended with ${asked.signal ?? `exit ${String(asked.status)}`}.`
    : `capped --enclosed couldn't start: ${asked.error.message}.`;
}

export function setup(): void {
  const why = cappedRunRefusal();
  if (why === undefined) return;
  const message =
    `Refusing to run: ${why} A test can run away with the machine's memory, so vitest runs only ` +
    "under a memory and time cap: use the make targets (make test, make test-file ARGS='…'), or " +
    "make capped ARGS='<command>'.";
  // Vitest's source-map lookup hides errors thrown from globalSetup, so print it as well.
  console.error(`\n${message}\n`);
  throw new Error(message);
}
