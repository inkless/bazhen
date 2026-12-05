// Reads crates/bazhen-capped's sources: the names a script, the falsify rail or the standards check
// passes or looks for on the capped rail are the ones the Rust capped reads, and the check vitest makes before it starts
// (host-guard's cap.ts) reads a run's scope, its variable and its systemd as capped makes them, so
// a change on either side fails here rather than at a run.

import { readFileSync } from "node:fs";
import { CAPPED_ENV, CAPPED_MIN_SYSTEMD, CAPPED_UNIT_PREFIX, SLICE } from "@bazhen/host-guard";
import { describe, expect, it } from "vitest";
import { CAPPED_RAIL, COUNTED_KILLS_FLAG, OWN_SCOPE_FLAG } from "./capped-contract.ts";

/** The falsify rail's runner, which runs each Rust test run of falsify and the holder sweep under
 * capped. */
const RAIL_RUNNER = "crates/bazhen-falsify/src/runner.rs";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

/** The value of `[pub[(crate)] ]const <name>: &str = "...";` in `source`. */
const rustConst = (source: string, name: string) =>
  new RegExp(`^(?:pub(?:\\(crate\\))? )?const ${name}: &str = "([^"]*)";$`, "m").exec(source)?.[1];

/** The value of `[pub[(crate)] ]const <name>: u32 = <n>;` in `source`. */
const rustNumber = (source: string, name: string) => {
  const found = new RegExp(`^(?:pub(?:\\(crate\\))? )?const ${name}: u32 = (\\d+);$`, "m").exec(
    source,
  )?.[1];
  return found === undefined ? undefined : Number(found);
};

describe("the capped contract", () => {
  it("names the flags and the kills variable as bazhen-capped does", () => {
    const args = read("crates/bazhen-capped/src/args.rs");
    const cli = read("crates/bazhen-capped/src/cli.rs");
    const rail = read(RAIL_RUNNER);
    // The standards check allows the flag only on the targets that count their tests' kills.
    const standards = read("crates/bazhen-standards/src/capped.rs");
    expect([
      rustConst(args, "COUNTED_KILLS_FLAG"),
      rustConst(args, "OWN_SCOPE_FLAG"),
      rustConst(rail, "KILLS_ENV"),
      rustConst(standards, "COUNTED_KILLS_FLAG"),
    ]).toEqual([
      COUNTED_KILLS_FLAG,
      OWN_SCOPE_FLAG,
      rustConst(cli, "KILLS_ENV"),
      COUNTED_KILLS_FLAG,
    ]);
    expect(rail).toContain(`"${OWN_SCOPE_FLAG}"`);
  });

  it("reads a run's scope, its variable and its oldest systemd as bazhen-capped makes them", () => {
    const caps = read("crates/bazhen-capped/src/caps.rs");
    const probe = read("crates/bazhen-capped/src/probe.rs");
    expect([
      rustConst(read("crates/bazhen-rails/src/lib.rs"), "SLICE"),
      rustConst(caps, "UNIT_PREFIX"),
      rustConst(caps, "CAPPED_ENV"),
      rustNumber(probe, "MIN_SYSTEMD"),
    ]).toEqual([SLICE, CAPPED_UNIT_PREFIX, CAPPED_ENV, CAPPED_MIN_SYSTEMD]);
    // The run's unit is named in probe.rs, apart from the prefix caps.rs reads it by.
    expect(probe).toContain(`format!("${CAPPED_UNIT_PREFIX}{}-{}.scope"`);
  });

  it("words the line falsify reads what a run left running from as the rail's tests do", () => {
    expect(read("crates/bazhen-capped/src/report.rs")).toContain(
      '"capped: stopped {n} process(es) its command left running{names}"',
    );
  });

  it("runs a rail scripts/xtask.sh builds from bazhen-capped", () => {
    const [script, rail] = CAPPED_RAIL;
    expect(read(script)).toMatch(new RegExp(`^  ${rail}\\)\\n    package=bazhen-capped$`, "m"));
  });
});
