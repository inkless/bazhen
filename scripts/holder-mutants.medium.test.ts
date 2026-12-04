import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { GROUPS, MACOS_FILES } from "./holder-mutants.ts";

describe("the macos group", () => {
  it("holds every module the holder compiles only on macOS, so none of them lands in rest", () => {
    const lib = readFileSync(
      new URL("../crates/bazhen-holder/src/lib.rs", import.meta.url),
      "utf8",
    );
    const modules = [
      ...lib.matchAll(/#\[cfg\(target_os = "macos"\)\]\s*(?:pub(?:\([^)]*\))? )?mod (\w+);/g),
    ].map((m) => `${m[1]}.rs`);
    expect(modules).toEqual(["macos.rs"]);
    expect(MACOS_FILES).toEqual(modules);
  });
});

describe("the groups make test-real takes", () => {
  it("are every group whose code the container's Linux compiles, as bazhen-test-real lists them", () => {
    const args = readFileSync(
      new URL("../crates/bazhen-test-real/src/args.rs", import.meta.url),
      "utf8",
    );
    const listed = /^pub const MUTANT_GROUPS: \[&str; \d+\] = \[([^\]]*)\];$/m.exec(args);
    expect(listed).not.toBeNull();
    const names = [...String(listed?.[1]).matchAll(/"([^"]*)"/g)].map((m) => m[1]);
    expect(GROUPS.macos.platform).toBe("darwin");
    expect(names).toEqual(
      Object.entries(GROUPS)
        .filter(([, spec]) => spec.platform === undefined)
        .map(([name]) => name),
    );
  });
});
