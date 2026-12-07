import { describe, expect, it } from "vitest";
import { type CorpusCase, caseContent, parseCorpus, parseRules } from "./standards-corpus-cases.ts";

const DECODERS = "standards/corpus/decoders.toml";

const decoders = [
  "[rules]",
  "'decoders.unlisted' = '^(?<file>[^:]+)::(?<item>\\w+): takes bytes from outside$'",
  "",
  "[base.files]",
  "\"crates/p/src/lib.rs\" = '''",
  "pub fn decode(b: &[u8]) {}",
  "fn send(b: &[u8]) {}",
  "'''",
  '"crates/p/tests/api.rs" = "fn helper() {}"',
  "",
  "[[case]]",
  'name = "names one in neither list"',
  'from = "scripts/check-standards.test.ts › names one in neither list, whatever its name"',
  'uses = ["decoders.toml:FOREIGN_MACROS"]',
  'args = { fuzzed = { "crates/p/src/lib.rs::decode" = "decode" } }',
  'files = { "crates/p/src/two.rs" = "impl A {}" }',
  'drop = ["crates/p/tests/api.rs"]',
  "[[case.edit]]",
  'file = "crates/p/src/lib.rs"',
  'old = "fn send"',
  'new = "pub fn send"',
  "[[case.finding]]",
  'rule = "decoders.unlisted"',
  'file = "crates/p/src/lib.rs"',
  'item = "send"',
  'text = "crates/p/src/lib.rs::send: takes bytes from outside"',
  "",
  "[[case]]",
  'name = "accepts what the base has"',
].join("\n");

/** The decoders file with `line` put after its last case's name. */
const withLine = (line: string) => ({ [DECODERS]: `${decoders}\n${line}` });

/** The decoders file with an edit of lib.rs replacing `old`, on its last case. */
const editing = (old: string) =>
  withLine(`[[case.edit]]\nfile = "crates/p/src/lib.rs"\nold = "${old}"\nnew = "x"`);

/** What the one case `lines` make checks. */
const written = (...lines: string[]) =>
  parseCorpus({ [DECODERS]: ["[[case]]", ...lines].join("\n") }).map(caseContent);

/** What each case of the decoders file checks, with `base` for its api.rs line of the base. */
const over = (base: string) =>
  parseCorpus({
    [DECODERS]: decoders.replace('"crates/p/tests/api.rs" = "fn helper() {}"', base),
  }).map(caseContent);

/** Which part of the case a refusal names, parsing the decoders file with `line` added. */
function refusedAt(line: string): string {
  try {
    parseCorpus(withLine(line));
    return "parsed";
  } catch (error) {
    const part = /files key|drop\[\d+\]|edit\[\d+\]\.file|finding\[\d+\]\.file/.exec(String(error));
    return part?.[0] ?? String(error);
  }
}

/** The decoders file's first case. */
function firstCase(): CorpusCase {
  const [one] = parseCorpus({ [DECODERS]: decoders });
  if (one === undefined) throw new Error(`${DECODERS} has no case`);
  return one;
}

describe("parseCorpus", () => {
  it("resolves each case over its file's base: files, then drops, then edits", () => {
    expect(parseCorpus({ [DECODERS]: decoders })).toEqual([
      {
        family: "decoders",
        name: "names one in neither list",
        from: "scripts/check-standards.test.ts › names one in neither list, whatever its name",
        uses: ["decoders.toml:FOREIGN_MACROS"],
        args: { fuzzed: { "crates/p/src/lib.rs::decode": "decode" } },
        files: {
          "crates/p/src/lib.rs": "pub fn decode(b: &[u8]) {}\npub fn send(b: &[u8]) {}\n",
          "crates/p/src/two.rs": "impl A {}",
        },
        own: {
          "crates/p/src/lib.rs": "pub fn decode(b: &[u8]) {}\npub fn send(b: &[u8]) {}\n",
          "crates/p/src/two.rs": "impl A {}",
          "crates/p/tests/api.rs": null,
        },
        findings: [
          {
            rule: "decoders.unlisted",
            file: "crates/p/src/lib.rs",
            item: "send",
            text: "crates/p/src/lib.rs::send: takes bytes from outside",
          },
        ],
        patterns: {
          "decoders.unlisted": "^(?<file>[^:]+)::(?<item>\\w+): takes bytes from outside$",
        },
      },
      {
        family: "decoders",
        name: "accepts what the base has",
        uses: [],
        args: {},
        files: {
          "crates/p/src/lib.rs": "pub fn decode(b: &[u8]) {}\nfn send(b: &[u8]) {}\n",
          "crates/p/tests/api.rs": "fn helper() {}",
        },
        own: {},
        findings: [],
        patterns: {},
      },
    ]);
  });

  it("refuses a name two cases share, in one file or two", () => {
    expect(() => parseCorpus(withLine('[[case]]\nname = "accepts what the base has"'))).toThrow(
      `${DECODERS}: case "accepts what the base has" has the name of a case in ${DECODERS}`,
    );
    expect(() =>
      parseCorpus({
        [DECODERS]: decoders,
        "standards/corpus/attributes.toml": '[[case]]\nname = "names one in neither list"',
      }),
    ).toThrow(
      `${DECODERS}: case "names one in neither list" has the name of a case in ` +
        "standards/corpus/attributes.toml",
    );
  });

  it("refuses an edit whose old text isn't in its file exactly once, or a drop of no file", () => {
    expect(() => parseCorpus(editing("b: &[u8]"))).toThrow(
      /edit\[0\]: its old text is in crates\/p\/src\/lib\.rs 2 times, not once/,
    );
    expect(() => parseCorpus(editing("gone"))).toThrow(/0 times, not once/);
    expect(() => parseCorpus(withLine('drop = ["crates/p/src/gone.rs"]'))).toThrow(
      /drop names crates\/p\/src\/gone\.rs, which it doesn't have/,
    );
  });

  it("refuses a key no case has, a from not naming a test, and a line that isn't one", () => {
    expect(() => parseCorpus(withLine('expect = "nothing"'))).toThrow(/holds expect/);
    expect(() => parseCorpus(withLine('from = "names one in neither list"'))).toThrow(
      /from isn't <test file> › <test title>/,
    );
    expect(() =>
      parseCorpus(
        withLine(
          '[[case.finding]]\nrule = "decoders.unlisted"\nfile = "f"\nline = 0\ntext = "f:0: no"',
        ),
      ),
    ).toThrow(/finding\[0\]\.line isn't a line number/);
    expect(() => parseCorpus(withLine("[[case.finding]]\nrule = 'r'\nfile = 'f'"))).toThrow(
      /finding\[0\]\.text isn't a string/,
    );
  });

  it("refuses a path that leaves the case's tree or isn't one, wherever the case names it", () => {
    expect(
      [
        "files = { '/etc/passwd' = 'x' }",
        "files = { 'crates/../x.rs' = 'x' }",
        "files = { 'crates//x.rs' = 'x' }",
        "files = { 'crates/' = 'x' }",
        "drop = ['./crates/p/tests/api.rs']",
        "[[case.edit]]\nfile = '../lib.rs'\nold = 'a'\nnew = 'b'",
        "[[case.finding]]\nrule = 'decoders.unlisted'\nfile = '/x.rs'\ntext = 'x'",
      ].map((line) => refusedAt(line)),
    ).toEqual([
      "files key",
      "files key",
      "files key",
      "files key",
      "drop[0]",
      "edit[0].file",
      "finding[0].file",
    ]);
  });

  it("refuses a file that isn't TOML, or isn't under standards/corpus/, naming it", () => {
    expect(() => parseCorpus({ [DECODERS]: "[[case]\n" })).toThrow(DECODERS);
    expect(() => parseCorpus({ "standards/decoders.toml": decoders })).toThrow(
      "standards/decoders.toml isn't a case file",
    );
  });
});

describe("the rules", () => {
  it("reads each file's rules, with its family", () => {
    expect(parseRules({ [DECODERS]: decoders })).toEqual([
      {
        family: "decoders",
        id: "decoders.unlisted",
        pattern: /^(?<file>[^:]+)::(?<item>\w+): takes bytes from outside$/u,
      },
    ]);
  });

  it("refuses a finding whose rule its file doesn't declare, though another file does", () => {
    const finding = '[[case.finding]]\nrule = "decoders.unlisted"\nfile = "f"\ntext = "f: no"';
    expect(() =>
      parseCorpus({
        [DECODERS]: decoders,
        "standards/corpus/attributes.toml": `[[case]]\nname = "x"\n${finding}`,
      }),
    ).toThrow(
      'standards/corpus/attributes.toml: case "x" has a finding of rule decoders.unlisted, ' +
        "which its rules don't declare",
    );
  });

  it("refuses a rule id of another family, an id with no name, and a pattern that isn't one", () => {
    const rules = (line: string) => ({ [DECODERS]: `[rules]\n${line}` });
    expect(() => parseCorpus(rules("'attributes.x' = 'y'"))).toThrow(
      `${DECODERS}: rules."attributes.x" isn't an id of the decoders family`,
    );
    expect(() => parseCorpus(rules("'decoders.' = 'y'"))).toThrow(/isn't an id of the decoders/);
    expect(() => parseCorpus(rules("'decoders.x' = ''"))).toThrow(
      `${DECODERS}: rules."decoders.x" is an empty pattern`,
    );
    expect(() => parseCorpus(rules("'decoders.x' = '('"))).toThrow(
      `${DECODERS}: rules."decoders.x" isn't a pattern`,
    );
  });
});

describe("caseContent", () => {
  it("is the same for a case written in another order, named or traced otherwise", () => {
    expect(
      written(
        'name = "a"',
        'args = { fuzzed = { x = "1" }, notDecoders = { y = "2" } }',
        'files = { "b.rs" = "", "a.rs" = "" }',
      ),
    ).toEqual(
      written(
        'name = "b"',
        'from = "scripts/a.test.ts › b"',
        'files = { "a.rs" = "", "b.rs" = "" }',
        "[case.args]",
        'notDecoders = { y = "2" }',
        'fuzzed = { x = "1" }',
      ),
    );
  });

  it("differs when what the case checks differs, which the lists it names in uses aren't", () => {
    const one = firstCase();
    const content = caseContent(one);
    expect(
      [
        { ...one, own: { ...one.own, "crates/p/src/two.rs": "impl B {}" } },
        { ...one, own: { ...one.own, "crates/p/tests/api.rs": "fn helper() {}" } },
        { ...one, args: {} },
        { ...one, patterns: { "decoders.unlisted": "takes bytes" } },
        { ...one, findings: one.findings.map((f) => ({ ...f, item: "decode" })) },
        { ...one, family: "attributes" },
      ].map((changed) => caseContent(changed) === content),
    ).toEqual([false, false, false, false, false, false]);
    expect(caseContent({ ...one, uses: ["standards/signals.toml:ALLOWED_SIGNALS"] })).toBe(content);
  });

  it("is the same over another base, but for the files the case changes from it", () => {
    expect(over('"crates/p/tests/api.rs" = "fn other() {}"\n"crates/p/src/three.rs" = ""')).toEqual(
      over('"crates/p/tests/api.rs" = "fn helper() {}"'),
    );
  });
});
