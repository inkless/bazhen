// Holds the holder's protocol to the major number of the last release's. A terminal's holder goes on
// with the program it was started with while Bazhen is updated, so a daemon of another major can't
// speak to it, and what runs there is lost.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { isMain } from "./is-main.ts";

export const PROTOCOL_FILE = "crates/bazhen-holder-proto/src/version.rs";

/** A release's tag, `v0.1.0`, or a beta's, `v0.1.0-beta.1`, which people run as well. */
export const RELEASE_TAG = /^v(\d+)\.(\d+)\.(\d+)(?:-beta\.(\d+))?$/;

/** The numbers releases are in order by: a beta comes before what it is a beta of. */
const numbersOf = (tag: string): number[] =>
  (RELEASE_TAG.exec(tag) ?? []).slice(1).map((part) => Number(part ?? Infinity));

/** Whether the release `tag` comes after `other`. */
export function isNewer(tag: string, other: string): boolean {
  const [a, b] = [numbersOf(tag), numbersOf(other)];
  const at = a.findIndex((part, i) => part !== b[i]);
  return at >= 0 && (a[at] ?? 0) > (b[at] ?? 0);
}

/** The newest of `tags` that names a release, a beta too. */
export const lastRelease = (tags: readonly string[]): string | undefined =>
  tags
    .filter((tag) => RELEASE_TAG.test(tag))
    .reduce<string | undefined>(
      (last, tag) => (last === undefined || isNewer(tag, last) ? tag : last),
      undefined,
    );

/** The version the holder speaks, in `source`, its `PROTOCOL_FILE`. */
export function protocolVersion(source: string): string {
  const version = /^pub const PROTOCOL_VERSION: &str = "(\d+\.\d+)";$/m.exec(source)?.[1];
  if (version === undefined) throw new Error(`${PROTOCOL_FILE} has no PROTOCOL_VERSION to read`);
  return version;
}

const majorOf = (version: string) => version.split(".", 1)[0];

/** Why a holder that speaks `now` can't follow the release `tag`, whose holders speak `then`. */
export const majorFailure = (now: string, then: string, tag: string): string | undefined =>
  majorOf(now) === majorOf(then)
    ? undefined
    : `The holder's protocol is ${now}, and ${tag} speaks ${then}: another major. Every terminal ` +
      "open during the update would be lost, with what runs in it. Keep the major, and add to " +
      `the protocol only what an older holder may leave out (${PROTOCOL_FILE}). If it can't be ` +
      "done without a new major, ask the repository's owner first.";

/** What is wrong with the holder's protocol in the checkout `root`, beside its last release. */
export function holderMajorFailures(root: string): string[] {
  const git = (...args: string[]) =>
    execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
  if (git("rev-parse", "--is-shallow-repository") === "true") {
    return [
      "This checkout lacks its history, so it can't show which release was the last, and what " +
        "protocol its holder speaks: git fetch --unshallow --tags.",
    ];
  }
  // A release's own tag is on the commit it is built from.
  const own = new Set(git("tag", "--points-at", "HEAD").split("\n"));
  const tag = lastRelease(
    git("tag")
      .split("\n")
      .filter((name) => !own.has(name)),
  );
  if (tag === undefined) return [];
  const now = protocolVersion(readFileSync(join(root, PROTOCOL_FILE), "utf8"));
  const then = protocolVersion(git("show", `${tag}:${PROTOCOL_FILE}`));
  return [majorFailure(now, then, tag) ?? []].flat();
}

if (isMain(import.meta)) {
  const failures = holderMajorFailures(fileURLToPath(new URL("..", import.meta.url)));
  for (const failure of failures) console.error(failure);
  process.exitCode = failures.length;
}
