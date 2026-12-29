import { spawnSync } from "node:child_process";
import { expect, it } from "vitest";
import { debVersion } from "./desktop-version.ts";

/** Whether dpkg has the .deb of `one` as older than that of `other`. */
const isOlder = (one: string, other: string) =>
  spawnSync("dpkg", ["--compare-versions", debVersion(one), "lt", debVersion(other)]).status === 0;

// A Mac has no dpkg.
it.runIf(process.platform === "linux")(
  "has a .deb's betas come in order, and before what they are a beta of",
  () => {
    expect(isOlder("0.1.0-beta.2", "0.1.0-beta.10")).toBe(true);
    expect(isOlder("0.1.0-beta.10", "0.1.0")).toBe(true);
    expect(isOlder("0.1.0", "0.1.0-beta.10")).toBe(false);
  },
);
