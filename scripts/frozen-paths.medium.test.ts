// Runs the freeze on apps/daemon in a throwaway repository, against bases set up as CI and a
// developer's clone have them: a branch, origin/<branch> refs, and the merge commit a pull
// request's checkout sits on.

import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { checkFrozenPaths, STANDARDS_CHECKS } from "./check-standards.ts";
import { frozenPathFailures } from "./frozen-paths.ts";

const FROZEN = "apps/daemon is frozen until the Rust cutover; change the Rust daemon instead.";

let repo: string;

const env = (extra: Record<string, string> = {}): NodeJS.ProcessEnv => ({
  ...Object.fromEntries(
    Object.entries(process.env).filter(
      ([name]) => !name.startsWith("GIT_") && !name.startsWith("GITHUB_"),
    ),
  ),
  GIT_CONFIG_GLOBAL: "/dev/null",
  GIT_CONFIG_NOSYSTEM: "1",
  ...extra,
});

const git = (...args: string[]) =>
  execFileSync("git", args, { cwd: repo, env: env(), encoding: "utf8" }).trim();

function commit(files: Record<string, string | null>, message: string): string {
  for (const [file, text] of Object.entries(files)) {
    if (text === null) {
      git("rm", "--quiet", file);
    } else {
      mkdirSync(join(repo, file, ".."), { recursive: true });
      writeFileSync(join(repo, file), text);
      git("add", file);
    }
  }
  git("commit", "--quiet", "--allow-empty", "-m", message);
  return git("rev-parse", "HEAD");
}

const failures = (extra: Record<string, string> = {}) => frozenPathFailures(repo, env(extra));

beforeEach(() => {
  repo = realpathSync(mkdtempSync(join(tmpdir(), "bz-fixture-frozen-paths-")));
  git("init", "--quiet", "--initial-branch=main");
  git("config", "user.name", "Freeze Test");
  git("config", "user.email", "freeze@example.com");
  commit(
    {
      "apps/daemon/a.ts": "export const a = 'the first daemon file';\n",
      "apps/daemon/b.ts": "export const b = 'the second daemon file, long enough to rename';\n",
      "tests/api/x.test.ts": "export {};\n",
      "packages/protocol/p.ts": "export const p = 1;\n",
    },
    "base",
  );
  git("switch", "--quiet", "-c", "feature");
});

afterEach(() => {
  rmSync(repo, { recursive: true, force: true });
});

describe("the freeze on apps/daemon", () => {
  it("refuses a file added, edited or renamed under apps/daemon, naming each", () => {
    commit(
      {
        "apps/daemon/new.ts": "export {};\n",
        "apps/daemon/a.ts": "export const a = 'edited';\n",
      },
      "add and edit",
    );
    git("mv", "apps/daemon/b.ts", "apps/daemon/c.ts");
    commit({}, "rename");
    expect(failures()).toEqual([
      `apps/daemon/a.ts: edited. ${FROZEN}`,
      `apps/daemon/c.ts: renamed from apps/daemon/b.ts. ${FROZEN}`,
      `apps/daemon/new.ts: added. ${FROZEN}`,
    ]);
  });

  it("refuses a path that differs from apps/daemon only in case", () => {
    commit({ "Apps/Daemon/x.ts": "export {};\n" }, "add in another case");
    expect(failures()).toEqual([`Apps/Daemon/x.ts: added. ${FROZEN}`]);
  });

  it("refuses a file moved into apps/daemon from elsewhere", () => {
    git("mv", "packages/protocol/p.ts", "apps/daemon/p.ts");
    commit({}, "move in");
    expect(failures()).toEqual([`apps/daemon/p.ts: added. ${FROZEN}`]);
  });

  it("allows files deleted under apps/daemon, or moved out of it", () => {
    commit({ "apps/daemon/a.ts": null }, "delete");
    git("mv", "apps/daemon/b.ts", "packages/protocol/b.ts");
    commit({}, "move out");
    expect(failures()).toEqual([]);
  });

  it("allows changes outside apps/daemon, the suites and protocol both daemons use among them", () => {
    commit(
      {
        "tests/api/x.test.ts": "export const x = 2;\n",
        "tests/api/y.test.ts": "export {};\n",
        "packages/protocol/p.ts": "export const p = 2;\n",
      },
      "elsewhere",
    );
    expect(failures()).toEqual([]);
  });

  it("holds only the branch's own commits, not main's since it forked", () => {
    git("switch", "--quiet", "main");
    commit({ "apps/daemon/a.ts": "export const a = 'on main';\n" }, "main moves on");
    git("switch", "--quiet", "feature");
    commit({ "packages/protocol/p.ts": "export const p = 3;\n" }, "elsewhere");
    expect(failures()).toEqual([]);
  });

  it("on a pull request's merge commit, reports the pull request's changes alone", () => {
    const feature = commit({ "apps/daemon/new.ts": "export {};\n" }, "add");
    git("switch", "--quiet", "main");
    const main = commit({ "apps/daemon/a.ts": "export const a = 'on main';\n" }, "main moves on");
    git("update-ref", "refs/remotes/origin/main", main);
    git("switch", "--quiet", "--detach", main);
    git("merge", "--quiet", "--no-ff", "-m", "merge", feature);
    const merge = git("rev-parse", "HEAD");
    git("switch", "--quiet", "main");
    const later = commit(
      { "apps/daemon/b.ts": "export const b = 'later';\n" },
      "main moves on again",
    );
    git("update-ref", "refs/remotes/origin/main", later);
    git("switch", "--quiet", "--detach", merge);
    expect(failures({ GITHUB_BASE_REF: "main" })).toEqual([`apps/daemon/new.ts: added. ${FROZEN}`]);
  });

  it("holds a stacked pull request to the branch it is stacked on, from GITHUB_BASE_REF", () => {
    const stack = commit({ "apps/daemon/a.ts": "export const a = 'stacked';\n" }, "below");
    git("update-ref", "refs/remotes/origin/gz/below", stack);
    commit({ "packages/protocol/p.ts": "export const p = 4;\n" }, "above");
    expect([failures({ GITHUB_BASE_REF: "gz/below" }), failures()]).toEqual([
      [],
      [`apps/daemon/a.ts: edited. ${FROZEN}`],
    ]);
  });

  it("takes origin/main over a stale local main, without GITHUB_BASE_REF", () => {
    const edited = commit({ "apps/daemon/a.ts": "export const a = 'landed';\n" }, "landed");
    git("update-ref", "refs/remotes/origin/main", edited);
    expect(failures()).toEqual([]);
  });

  it("fails, rather than checks nothing, when the base doesn't resolve", () => {
    expect(failures({ GITHUB_BASE_REF: "gone" })).toEqual([
      expect.stringContaining("apps/daemon: origin/gone doesn't resolve"),
    ]);
  });

  it("fails, naming the base, when the base shares no history with HEAD", () => {
    git("switch", "--quiet", "--orphan", "unrelated");
    const unrelated = commit({ "notes.txt": "elsewhere\n" }, "unrelated");
    git("update-ref", "refs/remotes/origin/unrelated", unrelated);
    git("switch", "--quiet", "feature");
    expect(failures({ GITHUB_BASE_REF: "unrelated" })).toEqual([
      expect.stringMatching(
        /^apps\/daemon: can't diff HEAD against origin\/unrelated.*no merge base/,
      ),
    ]);
  });

  it("is one of the checks make check runs", () => {
    expect(STANDARDS_CHECKS).toContain(checkFrozenPaths);
  });
});
