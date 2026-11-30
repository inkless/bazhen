// Reads crates/bazhen-capped's sources: the names a script passes the capped rail are the ones
// the Rust capped reads, so a rename on either side fails here rather than at a run.

import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { CAPPED_RAIL, COUNTED_KILLS_FLAG, KILLS_ENV, OWN_SCOPE_FLAG } from "./capped-contract.ts";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

/** The value of `pub const <name>: &str = "...";` in `source`. */
const rustConst = (source: string, name: string) =>
  new RegExp(`^pub const ${name}: &str = "([^"]*)";$`, "m").exec(source)?.[1];

describe("the capped contract", () => {
  it("names the flags and the kills variable as bazhen-capped does", () => {
    const args = read("crates/bazhen-capped/src/args.rs");
    const cli = read("crates/bazhen-capped/src/cli.rs");
    expect([
      rustConst(args, "COUNTED_KILLS_FLAG"),
      rustConst(args, "OWN_SCOPE_FLAG"),
      rustConst(cli, "KILLS_ENV"),
    ]).toEqual([COUNTED_KILLS_FLAG, OWN_SCOPE_FLAG, KILLS_ENV]);
  });

  it("words the line falsify reads what a run left running from as falsify.test.ts does", () => {
    expect(read("crates/bazhen-capped/src/report.rs")).toContain(
      '"capped: stopped {n} process(es) its command left running{names}"',
    );
  });

  it("runs a rail scripts/xtask.sh builds from bazhen-capped", () => {
    const [script, rail] = CAPPED_RAIL;
    expect(read(script)).toMatch(new RegExp(`^  ${rail}\\)\\n    package=bazhen-capped$`, "m"));
  });
});
