import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// The Rust daemon ships its own copy of each file the TypeScript daemon reads from apps/daemon, so
// nothing that outlives apps/daemon reads it. While both are in the tree, a change to one copy
// alone would make the two daemons ship different roles or shell snippets.
const COPIES: readonly (readonly [string, string])[] = [
  ...["coordinator", "lead", "worker", "reviewer"].map(
    (role) => [`apps/daemon/roles/${role}.md`, `crates/bazhen-daemon/roles/${role}.md`] as const,
  ),
  ...["zsh", "bash", "fish"].map(
    (shell) =>
      [
        `apps/daemon/src/shells/integration/${shell}`,
        `crates/bazhen-daemon/src/shells/integration/${shell}`,
      ] as const,
  ),
];

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

describe("the files both daemons ship", () => {
  it.each(COPIES)("has %s the same as %s", (typescript, rust) => {
    expect(read(rust)).toBe(read(typescript));
  });
});
