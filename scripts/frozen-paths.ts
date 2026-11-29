// The TypeScript daemon is retired at the Rust cutover, which deletes apps/daemon and this check
// with it. Until then a change may only delete files there.

import { execFileSync } from "node:child_process";

export const FROZEN_PATHS = ["apps/daemon"] as const;

const FROZEN = "apps/daemon is frozen until the Rust cutover; change the Rust daemon instead.";

const CHANGES: Record<string, string> = { A: "added", M: "edited", T: "edited", C: "copied" };

const gitIn = (cwd: string, env: NodeJS.ProcessEnv, ...args: string[]) =>
  execFileSync("git", args, { cwd, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });

function resolves(cwd: string, env: NodeJS.ProcessEnv, ref: string): boolean {
  try {
    gitIn(cwd, env, "rev-parse", "--verify", "--quiet", `${ref}^{commit}`);
    return true;
  } catch {
    return false;
  }
}

/**
 * The ref a change is held against: a pull request's base, which CI names in GITHUB_BASE_REF,
 * and otherwise main, as origin has it when there is a remote.
 */
export function frozenBase(env: NodeJS.ProcessEnv, has: (ref: string) => boolean): string {
  const target = env["GITHUB_BASE_REF"];
  if (target) return `origin/${target}`;
  return has("origin/main") ? "origin/main" : "main";
}

/** Every file the commits since the merge base with the base add, edit, rename or copy there. */
export function frozenPathFailures(cwd: string, env: NodeJS.ProcessEnv): string[] {
  const base = frozenBase(env, (ref) => resolves(cwd, env, ref));
  if (!resolves(cwd, env, base)) {
    return [
      `${FROZEN_PATHS.join(", ")}: ${base} doesn't resolve, so the freeze can't be checked ` +
        "(a shallow clone needs fetch-depth: 0).",
    ];
  }
  let listed: string;
  try {
    listed = gitIn(
      cwd,
      env,
      "diff",
      "-M",
      "--name-status",
      "--diff-filter=AMRCT",
      `${base}...HEAD`,
      "--",
      ...FROZEN_PATHS.map((path) => `:(icase)${path}`),
    );
  } catch (err) {
    const said = String(Reflect.get(Object(err), "stderr") ?? err).trim();
    return [
      `${FROZEN_PATHS.join(", ")}: can't diff HEAD against ${base}, so the freeze can't be checked: ${said}`,
    ];
  }
  return listed
    .split("\n")
    .filter(Boolean)
    .map((line) => {
      const [status = "", path = "", to] = line.split("\t");
      return to === undefined
        ? `${path}: ${CHANGES[status[0] ?? ""] ?? "changed"}. ${FROZEN}`
        : `${to}: ${status.startsWith("R") ? "renamed" : "copied"} from ${path}. ${FROZEN}`;
    });
}
