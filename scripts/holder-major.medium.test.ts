// The check as the standards check and a release run it: on a repository with its releases' tags.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { afterEach, beforeEach, expect, it } from "vitest";
import { holderMajorFailures, PROTOCOL_FILE } from "./holder-major.ts";

let scratch = "";
let repo = "";
beforeEach(() => {
  scratch = mkdtempSync(join(tmpdir(), "holder-major-"));
  repo = join(scratch, "repo");
  mkdirSync(repo);
  git("init", "--quiet");
});
afterEach(() => rmSync(scratch, { recursive: true, force: true }));

function git(...args: string[]): void {
  const who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
  execFileSync("git", [...who, "-c", "commit.gpgsign=false", ...args], { cwd: repo });
}

/** Commits a source that speaks `version`. */
function speaks(version: string): void {
  const file = join(repo, PROTOCOL_FILE);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, `pub const PROTOCOL_VERSION: &str = "${version}";\n`);
  git("add", ".");
  git("commit", "--quiet", "--allow-empty", "-m", version);
}

it("has nothing to hold the protocol to before the first release", () => {
  speaks("2.0");
  expect(holderMajorFailures(repo)).toEqual([]);
});

it("stops at another major than the last release's, also on the commit tagged for the next", () => {
  speaks("1.9");
  git("tag", "v0.1.0");
  speaks("1.10");
  expect(holderMajorFailures(repo)).toEqual([]);
  speaks("2.0");
  const stopped = [expect.stringContaining("2.0, and v0.1.0 speaks 1.9")];
  expect(holderMajorFailures(repo)).toEqual(stopped);
  git("tag", "v0.2.0");
  expect(holderMajorFailures(repo)).toEqual(stopped);
});

it("holds a beta's protocol to the beta before it", () => {
  speaks("1.9");
  git("tag", "v0.1.0-beta.1");
  speaks("2.0");
  git("tag", "v0.1.0-beta.2");
  const stopped = [expect.stringContaining("2.0, and v0.1.0-beta.1 speaks 1.9")];
  expect(holderMajorFailures(repo)).toEqual(stopped);
});

it("stops in a checkout without its history, which can't show the releases", () => {
  speaks("1.9");
  speaks("1.10");
  const shallow = join(scratch, "shallow");
  git("clone", "--quiet", "--depth", "1", pathToFileURL(repo).href, shallow);
  expect(holderMajorFailures(shallow)).toEqual([expect.stringContaining("git fetch --unshallow")]);
});
