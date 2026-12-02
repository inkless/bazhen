import { describe, expect, it } from "vitest";
import { parseLists } from "./standards-lists.ts";

const VALID: Readonly<Record<string, string>> = {
  "signals.toml": [
    'PRODUCT_CHOKEPOINTS = ["crates/a/src/guard.rs"]',
    "[SIGNAL_CHOKEPOINTS]",
    '"crates/a/src/guard.rs" = "checks the target"',
    '[[ALLOWED_SIGNALS."scripts/a.ts"]]',
    "code = 'run\\(\"ps\", \\{ timeout \\}'",
    "at = '\\btimeout\\b'",
    'why = "ps, which Node kills"',
    "count = 2",
    '[[ALLOWED_SIGNALS."scripts/a.ts"]]',
    "code = '[\\s\\S]*'",
    'why = "fixtures"',
    "fixture = true",
    "[NON_SIGNALLING_CLOSES]",
  ].join("\n"),
  "decoders.toml": [
    '[FOREIGN_MACROS."tracing::debug"]',
    'reason = "read it"',
    '[FOREIGN_MACROS."tracing::debug".read.tracing]',
    'version = "0.1.44"',
    'checksum = "63e7"',
    "[FUZZED_DECODERS]",
    '"crates/a/src/lib.rs::decode" = "frame"',
    "[NOT_DECODERS]",
    '"crates/a/src/lib.rs::second" = "parses nothing"',
    '"crates/a/src/lib.rs::first" = "reads no bytes"',
    "[PUBLIC_BYTE_FIELDS]",
  ].join("\n"),
  "crates.toml": [
    'HEAVY_CRATES = ["tokio", "hyper"]',
    "[UNSAFE_MODULES]",
    "[CFG_ALLOWED]",
    'test = "nextest builds it"',
    "[CFG_VALUES]",
    'target_os = ["linux", "macos"]',
    "[MACRO_MODULES]",
    "[RUST_FLAG_EXEMPT]",
    "[HEAVY_ALLOWED]",
    "[HARNESS_CRATES]",
    "[HARNESS_VOCABULARY]",
    "Codex.free = false",
    'Codex.why = "a HarnessId variant"',
    "[HARNESS_NAMED]",
    '"crates/a/src/lib.rs".names = ["Codex"]',
    '"crates/a/src/lib.rs".why = "names it"',
  ].join("\n"),
  "tests.toml": [
    'COUNTED_KILLS_TARGETS = ["test-falsify"]',
    "[COVERED_ELSEWHERE]",
    '"apps/web/src/App.tsx" = "tests/e2e/health.spec.ts"',
  ].join("\n"),
};

/** VALID with `file`'s text passed through `edit`, or dropped when `edit` gives undefined. */
const withFile = (file: string, edit: (text: string) => string | undefined) => ({
  ...VALID,
  [file]: edit(VALID[file] ?? ""),
});

describe("parseLists", () => {
  it("reads each table from its file, in the order the file lists it", () => {
    const lists = parseLists(VALID);
    expect(Object.keys(lists.NOT_DECODERS)).toEqual([
      "crates/a/src/lib.rs::second",
      "crates/a/src/lib.rs::first",
    ]);
    expect(lists.ALLOWED_SIGNALS["scripts/a.ts"]).toEqual([
      {
        code: /run\("ps", \{ timeout \}/,
        at: /\btimeout\b/,
        why: "ps, which Node kills",
        count: 2,
      },
      { code: /[\s\S]*/, why: "fixtures", fixture: true },
    ]);
    expect(lists.FOREIGN_MACROS).toEqual({
      "tracing::debug": {
        read: { tracing: { version: "0.1.44", checksum: "63e7" } },
        reason: "read it",
      },
    });
    expect(lists.HEAVY_CRATES).toEqual(["tokio", "hyper"]);
    expect(lists.CFG_VALUES).toEqual({ target_os: ["linux", "macos"] });
    expect(lists.HARNESS_VOCABULARY).toEqual({
      Codex: { free: false, why: "a HarnessId variant" },
    });
    expect(lists.HARNESS_NAMED).toEqual({
      "crates/a/src/lib.rs": { names: ["Codex"], why: "names it" },
    });
    expect(lists.MACRO_MODULES).toEqual({});
  });

  it("refuses a missing file", () => {
    expect(() => parseLists(withFile("tests.toml", () => undefined))).toThrow(
      "standards/tests.toml is missing.",
    );
  });

  it("refuses a file that isn't TOML", () => {
    expect(() => parseLists(withFile("crates.toml", (t) => `${t}\n[UNSAFE_MODULES`))).toThrow(
      /^standards\/crates\.toml isn't TOML: /,
    );
  });

  it("refuses a table no rule reads", () => {
    expect(() => parseLists(withFile("tests.toml", (t) => `${t}\n[COVERED_ELSEWHER]`))).toThrow(
      "standards/tests.toml has COVERED_ELSEWHER, which no rule reads.",
    );
  });

  it("refuses a file that lacks one of its tables", () => {
    expect(() =>
      parseLists(withFile("decoders.toml", (t) => t.replace("[PUBLIC_BYTE_FIELDS]", ""))),
    ).toThrow("standards/decoders.toml lacks PUBLIC_BYTE_FIELDS.");
  });

  it("refuses a reason that isn't a string", () => {
    expect(() =>
      parseLists(withFile("decoders.toml", (t) => t.replace('= "parses nothing"', "= 1"))),
    ).toThrow(
      'standards/decoders.toml: NOT_DECODERS."crates/a/src/lib.rs::second" must be a string.',
    );
  });

  it("refuses a list where a table of reasons belongs", () => {
    expect(() =>
      parseLists(
        withFile("tests.toml", (t) =>
          t.replace(/\[COVERED_ELSEWHERE\][\s\S]*/, 'COVERED_ELSEWHERE = ["apps/web/src/App.tsx"]'),
        ),
      ),
    ).toThrow("standards/tests.toml: COVERED_ELSEWHERE must be a table.");
  });

  it("refuses a list that holds anything but strings", () => {
    expect(() =>
      parseLists(withFile("crates.toml", (t) => t.replace('["tokio", "hyper"]', '["tokio", 1]'))),
    ).toThrow("standards/crates.toml: HEAVY_CRATES[1] must be a string.");
  });

  it("refuses a key an allowed signal doesn't have", () => {
    expect(() =>
      parseLists(withFile("signals.toml", (t) => t.replace("count = 2", 'count = 2\nflags = "i"'))),
    ).toThrow(
      'standards/signals.toml: ALLOWED_SIGNALS."scripts/a.ts"[0] has flags, which no rule reads.',
    );
  });

  it("refuses an allowed signal with no reason", () => {
    expect(() =>
      parseLists(withFile("signals.toml", (t) => t.replace('why = "fixtures"\n', ""))),
    ).toThrow('standards/signals.toml: ALLOWED_SIGNALS."scripts/a.ts"[1] lacks why.');
  });

  it("refuses an allowed signal whose code isn't a pattern", () => {
    expect(() =>
      parseLists(
        withFile("signals.toml", (t) => t.replace("code = '[\\s\\S]*'", "code = '[\\s\\S'")),
      ),
    ).toThrow(
      /^standards\/signals\.toml: ALLOWED_SIGNALS\."scripts\/a\.ts"\[1\]\.code isn't a pattern: /,
    );
  });

  it("refuses an empty pattern, which would match everywhere", () => {
    expect(() =>
      parseLists(withFile("signals.toml", (t) => t.replace("at = '\\btimeout\\b'", "at = ''"))),
    ).toThrow(
      'standards/signals.toml: ALLOWED_SIGNALS."scripts/a.ts"[0].at must not be empty, which would match everywhere.',
    );
  });

  it("refuses a count that isn't a whole number above 0", () => {
    for (const count of ["0", "1.5", '"2"']) {
      expect(() =>
        parseLists(withFile("signals.toml", (t) => t.replace("count = 2", `count = ${count}`))),
      ).toThrow(
        'standards/signals.toml: ALLOWED_SIGNALS."scripts/a.ts"[0].count must be a whole number above 0.',
      );
    }
  });

  it("refuses a fixture flag that isn't true or false", () => {
    expect(() =>
      parseLists(withFile("signals.toml", (t) => t.replace("fixture = true", 'fixture = "yes"'))),
    ).toThrow(
      'standards/signals.toml: ALLOWED_SIGNALS."scripts/a.ts"[1].fixture must be true or false.',
    );
  });

  it("refuses a foreign macro whose crate lacks its checksum", () => {
    expect(() =>
      parseLists(withFile("decoders.toml", (t) => t.replace('checksum = "63e7"\n', ""))),
    ).toThrow(
      'standards/decoders.toml: FOREIGN_MACROS."tracing::debug".read.tracing lacks checksum.',
    );
  });

  it("refuses a harness name whose freedom isn't true or false", () => {
    expect(() =>
      parseLists(
        withFile("crates.toml", (t) => t.replace("Codex.free = false", 'Codex.free = "no"')),
      ),
    ).toThrow("standards/crates.toml: HARNESS_VOCABULARY.Codex.free must be true or false.");
  });
});
