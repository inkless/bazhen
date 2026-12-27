import { describe, expect, it } from "vitest";
import { type LineAt, lineAfter } from "./line-keys.ts";

const FILES = [
  {
    id: "a",
    lines: [
      { side: "deletions", line: 1, marked: "-one" },
      { side: "additions", line: 1, marked: "+two" },
    ],
  },
  { id: "b", lines: [{ side: "additions", line: 7, marked: " three" }] },
] as const;

const at = (id: string, side: LineAt["side"], line: number): LineAt => ({ id, side, line });

describe("lineAfter", () => {
  it.each([
    ["the next line", at("a", "deletions", 1), 1, at("a", "additions", 1)],
    ["the next file's first", at("a", "additions", 1), 1, at("b", "additions", 7)],
    ["the last file's last", at("b", "additions", 7), -1, at("a", "additions", 1)],
    ["nothing before the first", at("a", "deletions", 1), -1, undefined],
    ["nothing after the last", at("b", "additions", 7), 1, undefined],
  ] as const)("is %s", (_, from, by, to) => {
    expect(lineAfter(FILES, from, by)).toEqual(to);
  });
});
