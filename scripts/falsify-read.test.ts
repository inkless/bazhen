import { describe, expect, it } from "vitest";
import { changesCode, failsTest, newTests, titlesEachCase } from "./falsify-read.ts";
import type { TestCall } from "./test-calls.ts";

const lines = (...text: string[]) => `${text.join("\n")}\n`;
const tests = (...titles: string[]) => lines(...titles.map((t) => `it("${t}", () => {});`));
const each = (title: string) => `it.each(rows)("${title}", () => {});`;
const titled = (body: string[] | string): TestCall => ({
  title: "t %s",
  titleTokens: "[]",
  body: typeof body === "string" ? body : JSON.stringify(body),
});

describe("newTests", () => {
  it("counts a title new only when HEAD has more of it than the base", () => {
    const head = tests("b", "c", "a", "b", "b", "c");
    expect(newTests(tests("a", "b", "b"), head)).toEqual({ titles: ["c", "b"], formatted: [] });
    expect(newTests(undefined, head)).toEqual({ titles: ["b", "c", "a"], formatted: [] });
  });

  it("counts a title it can't read by its tokens, and names the new ones once as null", () => {
    const base = lines("it(name, () => {});", "it(gone, () => {});", "it(left, () => {});");
    const head = lines("it(name, () => {});", "it(other, () => {});", "it(more, () => {});");
    expect(newTests(base, head)).toEqual({ titles: [null], formatted: [] });
  });

  it("marks a new title formatted when a new call of it titles each case", () => {
    const found = newTests(
      lines(each("old %s")),
      lines(each("old %s"), each("new %s"), 'it("plain", () => {});'),
    );
    expect(found).toEqual({ titles: ["new %s", "plain"], formatted: ["new %s"] });
  });

  it("reads two titles differing only in a lone surrogate alike", () => {
    expect(newTests(tests("\\ud800x"), tests("\\udc00x"))).toEqual({ titles: [], formatted: [] });
  });

  it("says which side it can't read, and why", () => {
    const why = "an unterminated literal at offset 3";
    expect(newTests("it(`a", tests("a"))).toBe(`the base's copy has ${why}`);
    expect(newTests(tests("a"), "it(`a")).toBe(`HEAD's copy has ${why}`);
  });
});

describe("titlesEachCase", () => {
  it("tells a call whose chain titles each case from one whose title is its own", () => {
    const calls = [
      titled(["it", ".", "each", "(", "rows", ")", "(", "\0", ")"]),
      titled(["test", ".", "concurrent", ".", "for", "(", "rows", ")", "(", "\0", ")"]),
      titled(["it", ".", "each", "`a`", "(", "\0", ")"]),
      titled(["it", "(", "\0", ",", "(", ")", "=>", "x", ".", "each", ")"]),
      titled(["it", ".", "runIf", "(", "x", ".", "for", ")", "(", "\0", ")"]),
      titled(["it", "(", "\0", ")"]),
      titled("it.each(rows)"),
    ];
    expect(calls.map(titlesEachCase)).toEqual([true, true, true, false, false, false, false]);
  });
});

describe("failsTest", () => {
  it("tells a test written with .fails from one that isn't", () => {
    const source = lines(
      'it.fails("inverted", () => {});',
      'test.concurrent.fails("too", () => {});',
      'it("plain", () => {});',
    );
    expect(["inverted", "too", "plain", "absent"].map((t) => failsTest(source, t))).toEqual([
      true,
      true,
      false,
      false,
    ]);
    expect(failsTest("it.fails(`a", "a")).toBe(false);
  });
});

describe("changesCode", () => {
  it("compares code by its tokens, or unreadable text without its whitespace", () => {
    const pairs: [string, string][] = [
      ["export const v = 2;\n", "export const v = 2; // BROKEN\n"],
      ["export const v = 2;\n", "export const v = 3;\n"],
      ['"a', '"a '],
      ['"a', '"b'],
      ["const v = 2;", "const v = 2;\n// one more token? no: a comment"],
      ["const v = 2;", "const v = 2; v;"],
    ];
    expect(pairs.map(([before, after]) => changesCode(before, after))).toEqual([
      false,
      true,
      false,
      true,
      false,
      true,
    ]);
  });
});
