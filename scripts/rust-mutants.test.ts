import { describe, expect, it } from "vitest";
import {
  failedOnAssertion,
  filterable,
  libtestTargets,
  mutantListing,
  nextestFilter,
  parseMutants,
  inTestCode,
  testCode,
  trackCallers,
  testEvents,
  unmutate,
} from "./rust-mutants.ts";

const LIB = "crates/bazhen-hook/src/lib.rs";

// Trimmed from `cargo mutants --list --json --diff` (cargo-mutants 27.1.0).
const mutant = (name: string, fn: { start: number; end: number } | null, diff?: string) => ({
  name: `${LIB}:${name}`,
  file: LIB,
  package: "bazhen-hook",
  genre: "FnValue",
  replacement: "true",
  span: { start: { line: 88, column: 5 }, end: { line: 90, column: 70 } },
  function:
    fn === null
      ? null
      : {
          function_name: "is_token",
          return_type: "-> bool",
          span: { start: { line: fn.start, column: 1 }, end: { line: fn.end, column: 2 } },
        },
  ...(diff === undefined ? {} : { diff }),
});

const DIFF =
  `--- ${LIB}\n+++ replace is_token -> bool with true\n` +
  "@@ -85,9 +85,7 @@\n fn is_token(id: &str) -> bool {\n-    !id.is_empty()\n+    true\n }\n";

// Trimmed from `cargo nextest list --message-format json` (nextest 0.9.152).
const listReport = (suites: Record<string, [pkg: string, binary: string]>) => ({
  "rust-suites": Object.fromEntries(
    Object.entries(suites).map(([id, [pkg, binary]]) => [
      id,
      { "package-name": pkg, "binary-name": binary, "binary-id": id, testcases: {} },
    ]),
  ),
});

const TARGETS = new Map([["bazhen-hook::bazhen_hook", "bazhen-hook"]]);

// Lines of nextest's `--message-format libtest-json-plus` output.
const event = (name: string, outcome: string, stdout?: string) =>
  JSON.stringify({
    type: "test",
    event: outcome,
    name,
    ...(stdout === undefined ? {} : { stdout }),
  });

const panic = (at: string, message = "assertion `left == right` failed") =>
  `\nthread 'tests::t' (1) panicked at ${at}:\n${message}\nnote: run with \`RUST_BACKTRACE=1\``;

describe("parseMutants", () => {
  it("names the mutated file in the patch's headers, where the listing names the mutant", () => {
    expect(parseMutants([mutant("88:5: replace is_token -> bool with true", null, DIFF)])).toEqual([
      {
        name: `${LIB}:88:5: replace is_token -> bool with true`,
        file: LIB,
        patch: `--- a/${LIB}\n+++ b/${LIB}\n@@ -85,9 +85,7 @@\n fn is_token(id: &str) -> bool {\n-    !id.is_empty()\n+    true\n }\n`,
      },
    ]);
  });

  it("refuses a listing that isn't one, or a mutant with no diff, rather than read no mutants", () => {
    for (const listing of [null, {}, "[]", [{ file: LIB }], [mutant("x", null)]]) {
      expect(() => parseMutants(listing)).toThrow(/not a cargo-mutants listing/);
    }
  });
});

describe("mutantListing", () => {
  it("reads the nothing cargo-mutants prints for a diff with no code to mutate as no mutants", () => {
    expect(mutantListing("")).toEqual([]);
    expect(mutantListing("\n")).toEqual([]);
  });

  it("reads a listing it printed, and refuses output that isn't JSON", () => {
    expect(mutantListing('[{"name":"x"}]\n')).toEqual([{ name: "x" }]);
    expect(() => mutantListing("warning: x")).toThrow(SyntaxError);
  });
});

describe("libtestTargets", () => {
  it("maps each binary's libtest prefix to its target, a crate's lib and bins sharing one", () => {
    expect(
      libtestTargets(
        listReport({
          "bazhen-hook": ["bazhen-hook", "bazhen_hook"],
          "bazhen-hook::bin/bazhen-hook": ["bazhen-hook", "bazhen-hook"],
          "holder-proto::contract": ["holder-proto", "contract"],
        }),
      ),
    ).toEqual(
      new Map([
        ["bazhen-hook::bazhen_hook", "bazhen-hook"],
        ["bazhen-hook::bazhen-hook", "bazhen-hook"],
        ["holder-proto::contract", "holder-proto::contract"],
      ]),
    );
  });

  it("drops a prefix two targets share, so no result is credited to the wrong test", () => {
    const targets = libtestTargets(
      listReport({
        x: ["x", "x"],
        "x::x": ["x", "x"],
        y: ["y", "y"],
      }),
    );
    expect(targets).toEqual(new Map([["y::y", "y"]]));
  });

  it("refuses a report without package and binary names", () => {
    expect(() => libtestTargets({ "rust-suites": { x: { testcases: {} } } })).toThrow(
      /not a nextest list report/,
    );
  });
});

describe("testEvents", () => {
  it("names each result by target and path, skipping other lines and unknown binaries", () => {
    const output = [
      "    Starting 2 tests across 2 binaries",
      '{"type":"test","event":"failed","name":"bazhen-hook::bazhen_hook$tests::cut',
      event("bazhen-hook::bazhen_hook$tests::a", "ok"),
      event("bazhen-hook::bazhen_hook$tests::b", "failed", "x"),
      event("other::other$tests::c", "failed"),
      JSON.stringify({ type: "suite", event: "failed" }),
    ].join("\n");
    expect(testEvents(output, TARGETS)).toEqual([
      { test: "bazhen-hook tests::a", event: "ok", stdout: "" },
      { test: "bazhen-hook tests::b", event: "failed", stdout: "x" },
    ]);
  });

  it("keeps the reason nextest gives for a test it ended", () => {
    const ended = JSON.stringify({
      type: "test",
      event: "failed",
      name: "bazhen-hook::bazhen_hook$tests::slow",
      reason: "time limit exceeded",
    });
    expect(testEvents(ended, TARGETS)).toEqual([
      {
        test: "bazhen-hook tests::slow",
        event: "failed",
        stdout: "",
        reason: "time limit exceeded",
      },
    ]);
  });
});

// A crate's source as rustfmt writes it: product code, a test module, and product code after it.
const SOURCE = [
  "pub fn double(x: u32) -> u32 {",
  "    x * 2",
  "}",
  "",
  "#[track_caller]",
  "pub fn checked(x: u32) -> u32 {",
  "    x",
  "}",
  "",
  "pub fn never() -> ! {",
  '    panic!("never")',
  "}",
  "",
  "#[cfg(test)]",
  "mod tests {",
  "    use super::*;",
  "",
  "    #[test]",
  "    fn doubles() {",
  "        assert_eq!(double(2), 4);",
  "        assert_eq!(checked(1), 1);",
  "    }",
  "}",
  "",
  "pub fn after() {}",
  "",
].join("\n");

const TESTS = { file: LIB, start: 14, end: 23 };
const unchanged = (_file: string, line: number) => line;

const result = (outcome: string, stdout: string) => ({ test: "t", event: outcome, stdout });

describe("testCode", () => {
  it("is each item under #[cfg(test)], to its closing brace at column 0", () => {
    expect(testCode(LIB, SOURCE)).toEqual([TESTS]);
  });

  it("is one line for an item that ends on its own line, and none for an item left open", () => {
    expect({
      oneLine: testCode(LIB, "#[cfg(test)]\n#[allow(x)]\nconst N: u8 = 1;\nfn f() {}\n"),
      open: testCode(LIB, "#[cfg(test)]\nmod tests {\n    fn t() {}\n"),
      notBare: testCode(LIB, "#[cfg(all(test, unix))]\nmod tests {\n}\n"),
    }).toEqual({ oneLine: [{ file: LIB, start: 1, end: 3 }], open: [], notBare: [] });
  });

  it("ends a one-line item whose brace a comment follows, before the product code after it", () => {
    const source = [
      "pub fn triple(x: u32) -> u32 {",
      "    check(x < 100);",
      "    x * 3",
      "}",
      "",
      "#[cfg(test)]",
      "fn fixture() -> u32 { 2 } // fixture",
      "",
      "fn check(ok: bool) {",
      '    assert!(ok, "broken");',
      "}",
      "",
      "#[cfg(test)]",
      "mod tests {",
      "    use super::*;",
      "",
      "    #[test]",
      "    fn triple_runs() {",
      "        let _ = triple(2);",
      "    }",
      "}",
      "",
    ].join("\n");
    const isTest = inTestCode(new Map([[LIB, source]]))(unchanged);
    expect({
      spans: testCode(LIB, source),
      checkFails: failedOnAssertion(result("failed", panic(`${LIB}:10:5`, "broken")), isTest),
    }).toEqual({
      spans: [
        { file: LIB, start: 6, end: 8 },
        { file: LIB, start: 13, end: 21 },
      ],
      checkFails: false,
    });
  });

  it("ends a module at its closing brace, whatever follows the brace on its line", () => {
    const source = "#[cfg(test)]\nmod tests {\n    fn t() {}\n} // tests\n\npub fn after() {}\n";
    expect(testCode(LIB, source)).toEqual([{ file: LIB, start: 1, end: 4 }]);
  });

  it("keeps a wrapped signature's column-0 lines inside its item", () => {
    const source = [
      "#[cfg(test)]",
      "fn long(",
      "    a: u32,",
      ") -> u32",
      "where",
      "    u32: Copy,",
      "{",
      "    a",
      "}",
      "",
      "pub fn after() {}",
    ].join("\n");
    expect(testCode(LIB, source)).toEqual([{ file: LIB, start: 1, end: 9 }]);
  });

  it("is the whole of a file in a crate's tests/", () => {
    expect(testCode("crates/bazhen-hook/tests/reply.rs", "fn a() {}\nfn b() {}")).toEqual([
      { file: "crates/bazhen-hook/tests/reply.rs", start: 1, end: 2 },
    ]);
  });
});

describe("trackCallers", () => {
  it("names the product functions marked #[track_caller], not the tests'", () => {
    const inTests = `${SOURCE}#[cfg(test)]\nmod more {\n    #[track_caller]\n    fn helper() {}\n}\n`;
    expect(trackCallers(inTests, testCode(LIB, inTests))).toEqual(["checked"]);
  });
});

describe("failedOnAssertion", () => {
  const isTest = inTestCode(new Map([[LIB, SOURCE]]))(unchanged);

  it("counts a failure that panicked at a line of test code", () => {
    expect(failedOnAssertion(result("failed", panic(`${LIB}:20:9`)), isTest)).toBe(true);
  });

  it("doesn't count a pass, a failure with no panic, or a panic anywhere but test code", () => {
    const at = (place: string) => failedOnAssertion(result("failed", panic(place)), isTest);
    expect({
      passed: failedOnAssertion(result("ok", panic(`${LIB}:20:9`)), isTest),
      noPanic: failedOnAssertion(result("failed", "test timed out"), isTest),
      productNoMutantLists: at(`${LIB}:11:5`),
      productAfterTheTests: at(`${LIB}:25:1`),
      trackCallerProduct: at(`${LIB}:21:9`),
      std: at(
        "/rustc/4d91de4e48198da2e33413efdcd9cd2cc0c46688/library/std/src/collections/hash/map.rs:1456:23",
      ),
      dependency: at("/home/u/.cargo/registry/src/index.crates.io-1/serde-1.0.0/src/de.rs:10:5"),
      unknownFile: at("crates/other/src/lib.rs:20:9"),
      proptestReport: failedOnAssertion(
        result("failed", panic(`${LIB}:20:9`, `Test failed: never at ${LIB}:11:5.`)),
        isTest,
      ),
    }).toEqual({
      passed: false,
      noPanic: false,
      productNoMutantLists: false,
      productAfterTheTests: false,
      trackCallerProduct: false,
      std: false,
      dependency: false,
      unknownFile: false,
      proptestReport: false,
    });
  });

  it("counts a panic in a file of a module declared #[cfg(test)] mod name;, and of each module in it", () => {
    const sources = new Map([
      ["crates/x/src/lib.rs", "pub mod a;\nmod b;\n"],
      ["crates/x/src/a.rs", "pub fn f() {}\n\n#[cfg(test)]\nmod tests;\n"],
      ["crates/x/src/a/tests.rs", "mod deep;\n\n#[test]\nfn t() {\n    assert!(false);\n}\n"],
      ["crates/x/src/a/tests/deep.rs", "#[test]\nfn d() {\n    assert!(false);\n}\n"],
      ["crates/x/src/b.rs", "mod c;\n\npub fn g() {\n    assert!(false);\n}\n"],
      ["crates/x/src/b/c.rs", "pub fn h() {\n    assert!(false);\n}\n"],
      ["crates/x/src/not.rs", "#[cfg(not(test))]\nmod tests;\n"],
      ["crates/x/src/not/tests.rs", "fn n() {\n    assert!(false);\n}\n"],
      ["crates/x/src/unix.rs", "#[cfg(all(test, unix))]\nmod tests;\n"],
      ["crates/x/src/unix/tests.rs", "fn u() {\n    assert!(false);\n}\n"],
    ]);
    const inModules = inTestCode(sources)(unchanged);
    const at = (place: string) => failedOnAssertion(result("failed", panic(place)), inModules);
    expect({
      testModule: at("crates/x/src/a/tests.rs:5:5"),
      nestedWithoutItsOwnCfg: at("crates/x/src/a/tests/deep.rs:3:5"),
      declaringFile: at("crates/x/src/a.rs:1:1"),
      productModule: at("crates/x/src/b.rs:4:5"),
      nestedInProduct: at("crates/x/src/b/c.rs:2:5"),
      notTest: at("crates/x/src/not/tests.rs:2:5"),
      testAndMore: at("crates/x/src/unix/tests.rs:2:5"),
    }).toEqual({
      testModule: true,
      nestedWithoutItsOwnCfg: true,
      declaringFile: false,
      productModule: false,
      nestedInProduct: false,
      notTest: false,
      testAndMore: false,
    });
  });

  it("reads a test module with an outer attribute before its cfg as product code", () => {
    const sources = new Map([
      ["crates/x/src/moved.rs", '#[path = "elsewhere.rs"]\n#[cfg(test)]\nmod tests;\n'],
      ["crates/x/src/moved/tests.rs", "fn m() {\n    assert!(false);\n}\n"],
      ["crates/x/src/inner.rs", "#![allow(dead_code)]\n\n#[cfg(test)]\nmod tests;\n"],
      ["crates/x/src/inner/tests.rs", "fn i() {\n    assert!(false);\n}\n"],
    ]);
    const inModules = inTestCode(sources)(unchanged);
    const at = (place: string) => failedOnAssertion(result("failed", panic(place)), inModules);
    expect({
      afterAnOuterAttribute: at("crates/x/src/moved/tests.rs:2:5"),
      afterTheFilesInnerAttribute: at("crates/x/src/inner/tests.rs:2:5"),
    }).toEqual({ afterAnOuterAttribute: false, afterTheFilesInnerAttribute: true });
  });

  it("counts a line of a test module calling its own #[track_caller] helper", () => {
    const sources = new Map([
      ["crates/x/src/lib.rs", "#[cfg(test)]\nmod testing;\n\n#[cfg(test)]\nmod tests;\n"],
      [
        "crates/x/src/testing.rs",
        "#[track_caller]\npub fn holds(ok: bool) {\n    assert!(ok);\n}\n",
      ],
      ["crates/x/src/tests.rs", "#[test]\nfn t() {\n    crate::testing::holds(false);\n}\n"],
    ]);
    const inModules = inTestCode(sources)(unchanged);
    expect(failedOnAssertion(result("failed", panic("crates/x/src/tests.rs:3:5")), inModules)).toBe(
      true,
    );
  });

  it("reads a place in the mutated file as the line it was before the mutant", () => {
    // The mutant made `double`'s three lines one, so every later line moved up two.
    const shrunk = inTestCode(new Map([[LIB, SOURCE]]))(unmutate("@@ -1,3 +1,1 @@\n", LIB));
    expect({
      movedTestLine: shrunk(LIB, 18),
      movedPastTheTests: shrunk(LIB, 22),
      inTheMutant: shrunk(LIB, 1),
    }).toEqual({ movedTestLine: true, movedPastTheTests: false, inTheMutant: false });
  });
});

describe("nextestFilter", () => {
  it("selects each test by its full path in its target's lib and bins", () => {
    expect(
      nextestFilter([
        { file: "bazhen-hook", title: "tests::a" },
        { file: "holder-proto::contract", title: "decodes" },
      ]),
    ).toBe(
      String.raw`(binary_id(/^bazhen-hook(::bin\/.*)?$/) & test(=tests::a)) | ` +
        String.raw`(binary_id(/^holder-proto::contract(::bin\/.*)?$/) & test(=decodes))`,
    );
  });

  it("names a target in one binary_id, its binaries included, as nextest refuses one matching nothing", () => {
    const filter = nextestFilter([{ file: "holder-proto", title: "tests::a" }]);
    const ids = [...filter.matchAll(/binary_id\(\/(.*?)\/\)/g)].map(
      ([, id = ""]) => new RegExp(id),
    );
    const binaries = [
      "holder-proto",
      "holder-proto::bin/holder",
      "holder-proto::fixtures",
      "holder-protox",
    ];
    expect(ids.map((id) => binaries.map((binary) => id.test(binary)))).toEqual([
      [true, true, false, false],
    ]);
  });

  it("refuses a name that would be read as filter syntax", () => {
    expect({
      plain: filterable({ file: "bazhen-hook", title: "tests::a" }),
      title: filterable({ file: "bazhen-hook", title: "a) | all() | test(b" }),
      target: filterable({ file: "x) | all(", title: "a" }),
    }).toEqual({ plain: true, title: false, target: false });
  });
});
