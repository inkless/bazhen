import { describe, expect, it } from "vitest";
import { staleBase, staleBases, withBase } from "./standards-corpus-bases.ts";

/** A family's file with this base and one case. */
const fileWith = (base: string) =>
  `[rules]\n"x.a" = 'a'\n\n[base.files]\n${base}\n\n[[case]]\nname = "n"\n`;

describe("the corpus's built bases", () => {
  it("holds each built family's base as the check's constants build it", () => {
    expect(staleBases()).toEqual([]);
  });

  it("names each path whose text differs or that one side lacks, and the command to rerun", () => {
    const toml = fileWith(`a = "same"\nb = "held"\nc = "only held"`);
    expect([
      staleBase("x", toml, { a: "same", b: "held", c: "only held" }),
      staleBase("x", toml, { a: "same", b: "built", d: "only built" }),
    ]).toEqual([
      undefined,
      "standards/corpus/x.toml: its base differs from what the check's constants build " +
        "(b, c, d); run `make corpus-bases` to write it again.",
    ]);
  });

  it("writes a base again in its order, leaving the rest of the file as it was", () => {
    const built = {
      "z.mk": "two\nlines\n",
      Makefile: "it's",
      "a/b.json": "'''",
      bell: "\u0007",
      tail: "line\nend'",
    };
    const toml = withBase(fileWith(`old = "gone"`), built);
    expect(toml).toBe(
      fileWith(
        [
          `"z.mk" = '''\ntwo\nlines\n'''`,
          `Makefile = "it's"`,
          `"a/b.json" = "'''"`,
          `bell = "\\u0007"`,
          `tail = "line\\nend'"`,
        ].join("\n"),
      ),
    );
    expect(staleBase("x", toml, built)).toBeUndefined();
  });

  it("refuses a file with no base table before its first case", () => {
    expect(() => withBase(`[rules]\n\n[[case]]\nname = "n"\n`, {})).toThrow(
      "no [base.files] table before the first case",
    );
  });
});
