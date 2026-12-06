import { describe, expect, it } from "vitest";
import { answer, READERS, serve } from "./falsify-serve.ts";
import { changesCode, corpusCases, failsTest, fileRefs, newTests } from "./falsify-read.ts";
import { testCalls } from "./test-calls.ts";

const lines = (...text: string[]) => `${text.join("\n")}\n`;

const asked = (request: unknown) => JSON.parse(answer(JSON.stringify(request))) as unknown;

describe("answer", () => {
  it("answers each kind of request with what its reader reads", () => {
    const source = lines('it("a", () => expect(f("x.ts")).toBe(1));');
    const other = lines('it.fails("b", () => {});');
    expect(asked({ calls: source })).toEqual({ ok: testCalls(source) });
    expect(asked({ literals: source, title: "a" })).toMatchObject({ ok: { own: [["x.ts"]] } });
    expect(asked({ newTests: other, base: source })).toEqual({ ok: newTests(source, other) });
    expect(asked({ newTests: other, base: null })).toEqual({ ok: newTests(undefined, other) });
    expect(asked({ failsTest: other, title: "b" })).toEqual({ ok: failsTest(other, "b") });
    expect(asked({ changesCode: source, after: other })).toEqual({
      ok: changesCode(source, other),
    });
    expect(asked({ refs: source, path: "a/x.ts" })).toEqual({ ok: fileRefs("a/x.ts", source) });
    expect(asked({ manifestNames: 'name = "a"' })).toEqual({ ok: ["a"] });
    const manifest = '{"name":"@bazhen/a","exports":{".":"./i.ts"}}';
    expect(asked({ exports: [["apps/a", manifest]] })).toEqual({
      ok: { "@bazhen/a": "apps/a/i.ts" },
    });
    expect(asked({ exports: [["apps/a", "{"]] })).toHaveProperty("unreadable");
    expect(asked({ exports: [["apps/a"]] })).toHaveProperty("refused");
    const corpus = { "standards/corpus/x.toml": '[[case]]\nname = "n"' };
    expect(asked({ corpusCases: corpus, base: {}, olds: {} })).toEqual({
      ok: corpusCases({}, corpus, {}),
    });
    expect(asked({ corpusCases: corpus, base: {}, olds: { a: { file: 1 } } })).toHaveProperty(
      "refused",
    );
    expect(asked({ report: "/none/r.json" })).toHaveProperty("refused");
    expect(asked({ listing: "/none/l.json", roots: [1] })).toHaveProperty("refused");
  });

  it("answers a source it can't read with why, and a request of no such shape as refused", () => {
    expect(asked({ calls: "it(`a" })).toEqual({ unreadable: testCalls("it(`a") });
    expect(asked({ newTests: "it(`a", base: null })).toEqual({
      unreadable: newTests(undefined, "it(`a"),
    });
    expect(asked({ literals: "it('a', () => {})" })).toHaveProperty("refused");
    expect(asked({ newTests: "x" })).toHaveProperty("refused");
    expect(asked({ tokens: "x" })).toHaveProperty("refused");
    expect(asked({ calls: 1 })).toHaveProperty("refused");
    expect(JSON.parse(answer("{"))).toHaveProperty("refused");
  });

  it("answers a title holding a lone surrogate with U+FFFD in its place, and keeps a pair", () => {
    const source = lines('it("\\ud800x", () => {});', 'it("\\ud83d\\ude00", () => {});');
    const line = answer(JSON.stringify({ calls: source }));
    expect(line).toContain('"title":"\ufffdx"');
    expect(JSON.parse(line)).toMatchObject({ ok: [{ title: "\ufffdx" }, { title: "\u{1f600}" }] });
  });

  it("answers a request whose reader throws as refused, rather than throwing", () => {
    const throwing = {
      ...READERS,
      testCalls: () => {
        throw new RangeError("Maximum call stack size exceeded");
      },
    };
    expect(JSON.parse(answer(JSON.stringify({ calls: "x" }), throwing))).toEqual({
      refused: "reading it threw: RangeError: Maximum call stack size exceeded",
    });
  });
});

describe("serve", () => {
  it("ends a request only at a newline, across chunks, U+2028 and U+2029 included", async () => {
    const source = 'it("a\u2028b\u2029c", () => {});\n';
    const request = JSON.stringify({ calls: source });
    async function* chunks() {
      yield request.slice(0, 10);
      yield `${request.slice(10)}\n{`;
      yield "\n";
    }
    const written: string[] = [];
    await serve(chunks(), (line) => written.push(line));
    expect(written.map((line) => JSON.parse(line))).toEqual([
      { ok: testCalls(source) },
      { refused: "the request isn't JSON" },
    ]);
    // Each answer is one line, ending at its one newline.
    expect(written.map((line) => line.split("\n"))).toEqual([
      [expect.any(String), ""],
      [expect.any(String), ""],
    ]);
  });
});
