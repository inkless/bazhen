import type { TextPiece } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { filledIn, joined, split } from "./marks.ts";

const PIECES: readonly TextPiece[] = [
  { kind: "words", text: "In " },
  { kind: "filled", with: "folder" },
  { kind: "words", text: "/" },
  { kind: "filled", with: "name" },
  { kind: "filled", with: "folder" },
];

describe("what is filled in", () => {
  it("is found again in the text as one, each by what it is called", () => {
    expect(split(joined(PIECES))).toEqual([
      { text: "In ", isMark: false },
      { text: "the project's folder", isMark: true },
      { text: "/", isMark: false },
      { text: "the agent's name", isMark: true },
      { text: "the project's folder", isMark: true },
    ]);
  });

  it("is said once each, and not at all where nothing is", () => {
    expect([filledIn(PIECES), filledIn([{ kind: "words", text: "the branch" }])]).toEqual([
      "the project's folder and the agent's name",
      null,
    ]);
  });

  it("leaves words alone that look like a mark of nothing it fills in", () => {
    expect(split("a \uE000other\uE001 b").every(({ isMark }) => !isMark)).toBe(true);
  });
});
