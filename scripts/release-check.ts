// `node scripts/release-check.ts`, before a release is built: what has to be so of the commit that is
// checked out. It reads this repository and GitHub, by `gh`, and changes nothing. $GITHUB_REPOSITORY is
// where the release will be.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { isMain } from "./is-main.ts";
import { newsOf, notesFile } from "./release-notes.ts";
import { isReleased, versionIn } from "./release-version.ts";

/** Where Bazhen's source is. */
const SOURCE = "inkless/bazhen";
/** What no pull request runs, so no rule can require it to merge. */
const MAC = "macos / rust (macos)";
/** Judges a pull request's new tests, so main's own run skips it. */
const NOT_ON_MAIN = "falsify";

export interface CheckRun {
  readonly name: string;
  readonly status: string;
  readonly conclusion: string | null;
}

/** Those of the checks `required` that aren't green in `runs`, and what each came to. */
export const notGreen = (required: readonly string[], runs: readonly CheckRun[]): string[] =>
  required.flatMap((name) => {
    const own = runs.filter((run) => run.name === name);
    if (own.length === 0) return [`${name}: never ran on this commit`];
    // Main's nightly run skips on the same commit what its own run has done.
    const maySkip = name === NOT_ON_MAIN || own.some((run) => run.conclusion === "success");
    const good = maySkip ? ["success", "skipped"] : ["success"];
    return own
      .filter(({ conclusion }) => !good.includes(conclusion ?? ""))
      .map(({ status, conclusion }) => `${name}: ${conclusion ?? status}`);
  });

/** What git and GitHub say of the commit. */
export interface Facts {
  readonly head: string;
  readonly onMain: boolean;
  /** The tag the run is on, none by hand. */
  readonly tag: string | undefined;
  readonly required: readonly string[];
  readonly runs: readonly CheckRun[];
  /** The tags of the releases that are out. */
  readonly out: readonly string[];
}

/** Why the checkout `root` can't be released, of what its own files say. */
export function fileFailures(root: string): string[] {
  const version = versionIn(root);
  if (!isReleased(version)) {
    return [`This is ${version}, a version between releases: make release-version ARGS=…`];
  }
  const notes = notesFile(version);
  if (!existsSync(join(root, notes))) return [`${notes}, what is new in it, isn't there.`];
  try {
    newsOf(readFileSync(join(root, notes), "utf8"));
    return [];
  } catch (error) {
    return [`${notes}: ${error instanceof Error ? error.message : String(error)}`];
  }
}

/** Why `version` can't be released from the commit of `facts`. */
export function commitFailures(version: string, facts: Facts): string[] {
  const { head, onMain, tag, required, runs, out } = facts;
  if (!onMain) return [`${head} isn't on main.`];
  const own = `v${version}`;
  return [
    ...(tag === undefined || tag === own ? [] : [`The tag is ${tag}, and this is ${version}.`]),
    ...(out.includes(own)
      ? [`${own} is out already. It is never made again, and its tag stays where it is.`]
      : []),
    ...(required.length > 0 ? [] : ["GitHub names no check that main requires."]),
    ...notGreen([...required, MAC], runs),
  ];
}

/** Each line `query` makes of GitHub's answer, all its pages. */
const asked = (path: string, query: string) =>
  execFileSync("gh", ["api", "--paginate", path, "--jq", query], {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  })
    .split("\n")
    .filter(Boolean);

if (isMain(import.meta)) {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const where = process.env["GITHUB_REPOSITORY"];
  if (where === undefined || process.argv.length > 2) {
    console.error("usage: GITHUB_REPOSITORY=<owner/name> node scripts/release-check.ts");
    process.exit(2);
  }
  const git = (...args: string[]) =>
    execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
  const failures = fileFailures(root);
  const version = versionIn(root);
  const head = git("rev-parse", "HEAD");
  const onMain = git("branch", "--remotes", "--contains", head, "--list", "origin/main") !== "";
  const runs = (path: string) =>
    asked(path, ".check_runs[] | { name, status, conclusion } | tojson").map((line): CheckRun =>
      JSON.parse(line),
    );
  const facts: Facts = {
    head,
    onMain,
    tag: process.env["GITHUB_REF_TYPE"] === "tag" ? process.env["GITHUB_REF_NAME"] : undefined,
    required: asked(
      `repos/${SOURCE}/rules/branches/main`,
      '.[] | select(.type == "required_status_checks") | .parameters.required_status_checks[].context',
    ),
    // GitHub may not even know a commit that isn't.
    runs: onMain ? runs(`repos/${SOURCE}/commits/${head}/check-runs?per_page=100`) : [],
    out: asked(`repos/${where}/releases?per_page=100`, ".[] | select(.draft | not) | .tag_name"),
  };
  failures.push(...commitFailures(version, facts));
  for (const failure of failures) console.error(failure);
  if (failures.length === 0) console.log(`${version} can be built from ${head}.`);
  process.exitCode = failures.length === 0 ? 0 : 1;
}
