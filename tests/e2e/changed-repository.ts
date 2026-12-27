import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { workDir } from "./env.ts";
import { uniqueName } from "./page.ts";

/** A repository in the run's folder with one file committed, then changed. */
export function changedRepository(): string {
  const dir = join(workDir(), uniqueName("changed"));
  mkdirSync(dir);
  const git = (...args: string[]) =>
    execFileSync("git", ["-c", "user.name=e2e", "-c", "user.email=e2e@localhost", ...args], {
      cwd: dir,
    });
  git("init", "--quiet", "--initial-branch=main");
  writeFileSync(join(dir, "count.ts"), "export const count = 1;\n");
  git("add", "count.ts");
  git("commit", "--quiet", "--no-gpg-sign", "--message=one");
  writeFileSync(join(dir, "count.ts"), "export const count = 2;\n");
  return dir;
}
