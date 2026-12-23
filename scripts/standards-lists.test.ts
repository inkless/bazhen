import { describe, expect, it } from "vitest";
import { parseLists } from "./standards-lists.ts";

const VALID: Readonly<Record<string, string>> = {
  "signals.toml": [
    'PRODUCT_CHOKEPOINTS = ["crates/a/src/guard.rs"]',
    "[SIGNAL_CHOKEPOINTS]",
    '"packages/a/src/signal.ts" = "checks the target"',
    '"crates/a/src/guard.rs" = "checks it too"',
    '[[ALLOWED_SIGNALS."scripts/a.ts"]]',
    "code = 'run\\(\"ps\", \\{ timeout \\}'",
    "at = '\\btimeout\\b'",
    'why = "ps, which Node kills"',
    "count = 2",
    '[[ALLOWED_SIGNALS."scripts/a.ts"]]',
    "code = '[\\s\\S]*'",
    'why = "fixtures"',
    "fixture = true",
  ].join("\n"),
  "tests.toml": [
    "[COVERED_ELSEWHERE]",
    '"apps/web/src/main.tsx" = "tests/e2e/app-shell.spec.ts"',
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
    expect(Object.keys(lists.SIGNAL_CHOKEPOINTS)).toEqual([
      "packages/a/src/signal.ts",
      "crates/a/src/guard.rs",
    ]);
    expect(lists.PRODUCT_CHOKEPOINTS).toEqual(["crates/a/src/guard.rs"]);
    expect(lists.ALLOWED_SIGNALS["scripts/a.ts"]).toEqual([
      {
        code: /run\("ps", \{ timeout \}/,
        at: /\btimeout\b/,
        why: "ps, which Node kills",
        count: 2,
      },
      { code: /[\s\S]*/, why: "fixtures", fixture: true },
    ]);
    expect(lists.COVERED_ELSEWHERE).toEqual({
      "apps/web/src/main.tsx": "tests/e2e/app-shell.spec.ts",
    });
  });

  it("refuses a missing file", () => {
    expect(() => parseLists(withFile("tests.toml", () => undefined))).toThrow(
      "standards/tests.toml is missing.",
    );
  });

  it("refuses a file that isn't TOML", () => {
    expect(() =>
      parseLists(withFile("signals.toml", (t) => `${t}\n[NON_SIGNALLING_CLOSES`)),
    ).toThrow(/^standards\/signals\.toml isn't TOML: /);
  });

  it("passes a table it doesn't read through unread, which the Rust reader holds", () => {
    // A Rust rule's list of the wrong shape, and a table no rule reads: each file's Rust reader,
    // crates/bazhen-standards/src/lists.rs, refuses both.
    const beside = withFile(
      "tests.toml",
      (t) => `COUNTED_KILLS_TARGETS = [1]\n${t}\n[COVERED_ELSEWHER]`,
    );
    expect(parseLists(beside)).toEqual(parseLists(VALID));
  });

  it("refuses a file that lacks one of the tables it reads", () => {
    expect(() =>
      parseLists(withFile("signals.toml", (t) => t.replace(/^PRODUCT_CHOKEPOINTS = .*\n/, ""))),
    ).toThrow("standards/signals.toml lacks PRODUCT_CHOKEPOINTS.");
  });

  it("refuses a reason that isn't a string", () => {
    expect(() =>
      parseLists(withFile("signals.toml", (t) => t.replace('= "checks it too"', "= 1"))),
    ).toThrow(
      'standards/signals.toml: SIGNAL_CHOKEPOINTS."crates/a/src/guard.rs" must be a string.',
    );
  });

  it("refuses a list where a table of reasons belongs", () => {
    expect(() =>
      parseLists(
        withFile("tests.toml", (t) =>
          t.replace(
            /\[COVERED_ELSEWHERE\][\s\S]*/,
            'COVERED_ELSEWHERE = ["apps/web/src/main.tsx"]',
          ),
        ),
      ),
    ).toThrow("standards/tests.toml: COVERED_ELSEWHERE must be a table.");
  });

  it("refuses a list that holds anything but strings", () => {
    expect(() =>
      parseLists(
        withFile("signals.toml", (t) =>
          t.replace('["crates/a/src/guard.rs"]', '["crates/a/src/guard.rs", 1]'),
        ),
      ),
    ).toThrow("standards/signals.toml: PRODUCT_CHOKEPOINTS[1] must be a string.");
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
});
