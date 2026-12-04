// Reads the falsify rail's Rust half: it installs the Node dependencies of the worktree its Rust
// tests run in as scripts/falsify.ts installs its own, so a change on either side fails here
// rather than as a test that passes in one half and not the other.

import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { INSTALL_MODES, installArgs } from "./falsify.ts";

const RAIL_RUST_HALF = "crates/bazhen-falsify/src/rust_half.rs";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

/** The strings of `[pub[(crate)] ]const <name>: [&str; <n>] = [...];` in `source`, or none. */
const rustStrings = (source: string, name: string) => {
  const list = new RegExp(
    `^(?:pub(?:\\(crate\\))? )?const ${name}: \\[&str; \\d+\\] = \\[([^\\]]*)\\];$`,
    "m",
  ).exec(source)?.[1];
  return Array.from(list?.matchAll(/"([^"]*)"/g) ?? [], (m) => m[1]);
};

describe("the falsify rail's install", () => {
  it("installs with the arguments and modes scripts/falsify.ts installs with", () => {
    const rail = read(RAIL_RUST_HALF);
    const args = rustStrings(rail, "INSTALL_ARGS");
    expect(rustStrings(rail, "INSTALL_MODES").map((mode) => [...args, mode])).toEqual(
      INSTALL_MODES.map((mode) => installArgs(mode)),
    );
  });
});
