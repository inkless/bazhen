// The corpus runner's own faults: what it refuses and how it keys a message. Kept apart from
// standards-corpus.test.ts, whose every title is a case's name.

import { describe, expect, it } from "vitest";
import type { CorpusCase, CorpusRule } from "./standards-corpus-cases.ts";
import {
  FAMILIES,
  argumentsOf,
  type CorpusEntry,
  corpusFiles,
  findingsOf,
  keyOf,
  staleUses,
  type Family,
} from "./standards-corpus.ts";

/** A case of `family` over `files`, with `args`. */
const aCase = (
  family: string,
  files: Record<string, string>,
  args: Record<string, unknown> = {},
  uses: string[] = [],
): CorpusCase => ({ family, name: "c", uses, args, files, findings: [], patterns: {} });

const rule = (id: string, pattern: RegExp): CorpusRule => ({
  family: id.slice(0, id.indexOf(".")),
  id,
  pattern,
});

/** A line comment holding `text`, built so this file's own source holds no directive. */
const comment = (text: string) => `${"/".repeat(2)} ${text}\n`;

const SWITCHED_OFF = rule("suppressions.switched-off", /switches a check off/u);

/** Why argumentsOf refuses case `c` of family `f`, or "taken". */
function refusal(c: CorpusCase, f: Family): string {
  try {
    argumentsOf(c, f);
    return "taken";
  } catch (error) {
    return String(error);
  }
}

/** A reader of the lists in `files`, by path, that throws on any other path. */
function listsIn(files: Readonly<Record<string, string>>): (path: string) => string {
  return (path) => {
    const text = files[path];
    if (text === undefined) throw new Error(`no ${path}`);
    return text;
  };
}

/** `value`, which the test knows is a function. */
function asFunction(value: unknown): (...args: unknown[]) => unknown {
  if (typeof value !== "function") throw new Error("not a function");
  return (...args) => Reflect.apply(value, undefined, args);
}

/** The family `name` of FAMILIES, which the tests below know is there. */
function familyNamed(name: string): Family {
  const found = FAMILIES[name];
  if (found === undefined) throw new Error(`no family ${name}`);
  return found;
}

describe("findingsOf", () => {
  const directive = { "a.ts": comment("eslint-disable-next-line no-console") };

  it("fails a case of a family FAMILIES lacks, never finding nothing for it", () => {
    expect(() => findingsOf(aCase("nope", directive), [SWITCHED_OFF])).toThrow(
      "no family nope in FAMILIES",
    );
  });

  it("fails a message no rule of its family finds, though another family's rule does", () => {
    const elsewhere = rule("decoders.any", /switches/u);
    expect(() => findingsOf(aCase("suppressions", directive), [elsewhere])).toThrow(
      /^no rule of the family finds "a\.ts:1: `eslint-disable-next-line` switches/,
    );
  });

  it("fails a message two rules of its family find", () => {
    const twice = [SWITCHED_OFF, rule("suppressions.any", /a check/u)];
    expect(() => findingsOf(aCase("suppressions", directive), twice)).toThrow(
      /^rules suppressions\.switched-off, suppressions\.any all find "a\.ts:1:/,
    );
  });

  it("fails a family whose function returns anything but a list of messages", () => {
    const odd = { odd: { run: () => [1], params: [] } };
    expect(() => findingsOf(aCase("odd", {}), [], odd)).toThrow(
      "the odd family's function returned no list of messages",
    );
  });

  it("fails a case that doesn't name in its uses a list its family reads live", () => {
    expect(() => findingsOf(aCase("allowed-signals", { "a.ts": "" }), [])).toThrow(
      "the allowed-signals family reads standards/signals.toml:ALLOWED_SIGNALS live, so the " +
        "case must name it in uses",
    );
  });

  it("fails an attributes case that doesn't name the cfg lists the scan reads live", () => {
    const cfg = { "crates/x/src/a.rs": '#[cfg(target_os = "linux")]\nfn f() {}\n' };
    const run = (uses: string[]) =>
      findingsOf(aCase("attributes", cfg, { unsafeModules: {} }, uses), []);
    expect(() => run([])).toThrow(
      "the attributes family reads standards/crates.toml:CFG_ALLOWED, " +
        "standards/crates.toml:CFG_VALUES live, so the case must name it in uses",
    );
    expect(run(["standards/crates.toml:CFG_ALLOWED", "standards/crates.toml:CFG_VALUES"])).toEqual(
      [],
    );
  });

  it("fails a signal-chokepoints case that leaves out any signals list the scan reads live", () => {
    const lists = [
      "standards/signals.toml:SIGNAL_CHOKEPOINTS",
      "standards/signals.toml:ALLOWED_SIGNALS",
      "standards/signals.toml:PRODUCT_CHOKEPOINTS",
    ];
    const missing = rule("signal-chokepoints.missing-chokepoint", /lists missing/u);
    const run = (uses: string[]) =>
      findingsOf(aCase("signal-chokepoints", { "a.ts": "" }, {}, uses), [missing]);
    expect(
      lists.map((left) => {
        try {
          return run(lists.filter((list) => list !== left));
        } catch (error) {
          return String(error);
        }
      }),
    ).toEqual(
      lists.map(
        (left) =>
          `Error: the signal-chokepoints family reads ${left} live, so the case must name it in uses`,
      ),
    );
    expect(new Set(run(lists).map((f) => f.rule))).toEqual(new Set([missing.id]));
  });

  it("fails a makefile case that doesn't name COUNTED_KILLS_TARGETS, which the scan reads live", () => {
    const any = rule("makefile.any", /^(?<file>Makefile)\b/u);
    const run = (uses: string[]) => findingsOf(aCase("makefile", {}, {}, uses), [any]);
    expect(() => run([])).toThrow(
      "the makefile family reads standards/tests.toml:COUNTED_KILLS_TARGETS live, so the case " +
        "must name it in uses",
    );
    const findings = run(["standards/tests.toml:COUNTED_KILLS_TARGETS"]);
    expect(new Set(findings.map((f) => f.rule))).toEqual(new Set([any.id]));
  });

  it("asks a heavy-dependencies case to name HEAVY_CRATES only when it leaves out heavy", () => {
    const lists = familyNamed("heavy-dependencies").lists;
    expect([lists?.(aCase("x", {})), lists?.(aCase("x", {}, { heavy: [] }))]).toEqual([
      ["standards/crates.toml:HEAVY_CRATES"],
      [],
    ]);
  });

  it("keys each message the check gives, in its order", () => {
    const two = {
      "a.ts": `${comment("eslint-disable-line")}x;\n${comment("eslint-disable-next-line")}`,
    };
    expect(
      findingsOf(aCase("suppressions", two), [SWITCHED_OFF]).map((f) => [f.rule, f.file, f.line]),
    ).toEqual([
      ["suppressions.switched-off", "a.ts", 1],
      ["suppressions.switched-off", "a.ts", 3],
    ]);
  });
});

describe("keyOf", () => {
  const any = [rule("f.any", /./u)];

  it("keys a message by its head: a path and line, a path and item, or a path alone", () => {
    expect(
      ["a/b.ts:12: no", "a/b.rs::T::f: no", "Makefile: no", "daemon: builds daemon → axum"].map(
        (text) => keyOf(text, any),
      ),
    ).toEqual([
      { rule: "f.any", file: "a/b.ts", line: 12, text: "a/b.ts:12: no" },
      { rule: "f.any", file: "a/b.rs", item: "T::f", text: "a/b.rs::T::f: no" },
      { rule: "f.any", file: "Makefile", text: "Makefile: no" },
      { rule: "f.any", file: "daemon", text: "daemon: builds daemon → axum" },
    ]);
  });

  it("keys a message by its rule's named groups where it has them", () => {
    const named = [rule("f.named", /^the target (?<file>\S+) at (?<line>\d+)$/u)];
    expect(keyOf("the target Makefile at 7", named)).toEqual({
      rule: "f.named",
      file: "Makefile",
      line: 7,
      text: "the target Makefile at 7",
    });
  });

  it("keys a message whole from its rule's groups when they name the file, never mixed with its head", () => {
    const fileOnly = [rule("f.file", /^(?<file>[^\s:]+):\d+: x$/u)];
    expect(keyOf("a.ts:3: x", fileOnly)).toEqual({
      rule: "f.file",
      file: "a.ts",
      text: "a.ts:3: x",
    });
  });

  it("fails a message with no head and no named file to key it by", () => {
    expect(() => keyOf("nothing to key", any)).toThrow('"nothing to key" names no file');
  });
});

describe("argumentsOf", () => {
  it("refuses an arg the family doesn't take, one it needs, and a tree of the wrong size", () => {
    expect([
      refusal(aCase("suppressions", { "a.ts": "" }, { extra: 1 }), familyNamed("suppressions")),
      refusal(aCase("decoders", {}, { fuzzed: {} }), familyNamed("decoders")),
      refusal(aCase("suppressions", { "a.ts": "", "b.ts": "" }), familyNamed("suppressions")),
      refusal(aCase("suppressions", {}), familyNamed("suppressions")),
    ]).toEqual([
      "Error: the suppressions family takes no arg extra",
      "Error: the decoders family needs the arg notDecoders",
      "Error: the suppressions family reads one file, and the case has 2",
      "Error: the suppressions family reads one file, and the case has 0",
    ]);
  });

  it("refuses files given to a family that reads none", () => {
    expect(
      refusal(
        aCase("base-list", { "a.ts": "" }, { before: [], files: 1 }),
        familyNamed("base-list"),
      ),
    ).toBe("Error: the base-list family reads no files, and the case has 1");
  });

  it("refuses an arg of another shape than its family takes", () => {
    expect([
      refusal(
        aCase("attributes", { "a.rs": "" }, { unsafeModules: [] }),
        familyNamed("attributes"),
      ),
      refusal(aCase("base-list", {}, { before: {}, files: 1 }), familyNamed("base-list")),
      refusal(aCase("base-list", {}, { before: [], files: "1" }), familyNamed("base-list")),
    ]).toEqual([
      "Error: the attributes family takes TOML table for the arg unsafeModules, and the case's is array",
      "Error: the base-list family takes TOML array for the arg before, and the case's is table",
      "Error: the base-list family takes TOML number for the arg files, and the case's is string",
    ]);
  });

  it("gives a reader of only what the case holds, and fails a read of anything else", () => {
    const [paths, read] = argumentsOf(
      aCase("makefile", { "b.mk": "b", Makefile: "m" }),
      familyNamed("makefile"),
    );
    const reader = (path: string): unknown => asFunction(read)(path);
    expect(paths).toEqual(["Makefile", "b.mk"]);
    expect(reader("b.mk")).toBe("b");
    expect(() => reader("c.mk")).toThrow("the check read c.mk, which the case lacks");
    expect(() => reader("constructor")).toThrow("the check read constructor, which the case lacks");
  });

  it("gives a set arg as a Set, a json arg parsed, and leaves out an optional arg not given", () => {
    const capped = argumentsOf(
      aCase("capped-scripts", {}, { file: "Makefile", scripts: {}, countsKills: ["t"] }),
      familyNamed("capped-scripts"),
    );
    const metadata = argumentsOf(
      aCase("metadata", {}, { metadata: '{"workspace_root":null}' }),
      familyNamed("metadata"),
    );
    expect({ capped, metadata }).toEqual({
      capped: ["Makefile", {}, undefined, new Set(["t"])],
      metadata: [{ workspace_root: null }, []],
    });
  });
});

describe("staleUses", () => {
  it("names each list a case says it reads that its file doesn't define at its top level", () => {
    const read = listsIn({
      "standards/signals.toml": "# GONE was here\nALLOWED_SIGNALS = []\n[x]\nDEEP = 1",
      "scripts/a.ts": "export const LIST = [];\n// const OLD = 1;",
      "a.json": "{}",
    });
    const uses = [
      "standards/signals.toml:ALLOWED_SIGNALS",
      "standards/signals.toml:GONE",
      "standards/signals.toml:DEEP",
      "scripts/a.ts:LIST",
      "scripts/a.ts:OLD",
      "a.json:X",
      "standards/gone.toml:X",
      "no colon",
    ];
    expect(staleUses(aCase("x", {}, {}, uses), read)).toEqual([
      "standards/signals.toml:GONE: standards/signals.toml has no GONE",
      "standards/signals.toml:DEEP: standards/signals.toml has no DEEP",
      "scripts/a.ts:OLD: scripts/a.ts has no OLD",
      "a.json:X: a.json is neither a .toml nor a .ts file",
      "standards/gone.toml:X: there is no standards/gone.toml",
      "no colon isn't <file>:<NAME>",
    ]);
  });
});

/** An entry under the corpus folder, of `kind`, as readdirSync would give it. */
const entry = (name: string, kind: "file" | "folder" | "link"): CorpusEntry => ({
  name,
  parentPath: "standards/corpus",
  isFile: () => kind === "file",
  isDirectory: () => kind === "folder",
});

describe("corpusFiles", () => {
  it("takes the files under the corpus, and refuses a link rather than skip or follow it", () => {
    expect(corpusFiles([entry("a.toml", "file"), entry("sub", "folder")])).toEqual([
      "standards/corpus/a.toml",
    ]);
    expect(() => corpusFiles([entry("a.toml", "file"), entry("b.toml", "link")])).toThrow(
      "standards/corpus/b.toml is neither a file nor a folder",
    );
  });
});
