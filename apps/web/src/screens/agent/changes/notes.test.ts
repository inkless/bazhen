import { describe, expect, it } from "vitest";
import type { Quoted } from "../../../subjects/comments.ts";
import { type DiffLine, quoted } from "./diff-lines.ts";
import { fileId } from "./files.ts";
import { notesOf, placedUnder } from "./notes.ts";

const LINES: readonly DiffLine[] = [
  { side: "additions", line: 1, marked: " one" },
  { side: "deletions", line: 2, marked: "-two" },
  { side: "additions", line: 2, marked: "+three" },
];

/** The lines `from` to `to` of `path`, or of another file for lines it doesn't have. */
function at(path: string, from: number, to = from): Quoted {
  const made = quoted({ repository: "/lark", path }, LINES, { from, to });
  if (made === null) throw new Error("no such lines");
  return made;
}

const id = (path: string) => fileId({ repository: "/lark", path });
const linesOf = (file: string) => (file === id("a.ts") ? LINES : []);
const comment = (number: number, on: Quoted) => ({ id: number, at: on, text: "?" });

describe("notesOf", () => {
  it("gives each file its notes, the field first and none for the comment in it", () => {
    const comments = [
      comment(1, at("a.ts", 0)),
      comment(2, at("a.ts", 2)),
      comment(3, at("b.ts", 0)),
    ];
    const draft = { at: at("a.ts", 2), text: "", editing: 2 };
    const notes = notesOf({ comments, draft }, linesOf);
    expect([...notes]).toEqual([
      [
        id("a.ts"),
        [
          { kind: "writing", at: at("a.ts", 2), span: { from: 2, to: 2 } },
          { kind: "comment", comment: comments[0], span: { from: 0, to: 0 } },
        ],
      ],
      [id("b.ts"), [{ kind: "comment", comment: comments[2], span: null }]],
    ]);
  });
});

describe("placedUnder", () => {
  it.each([
    [
      { from: 0, to: 1 },
      { side: "deletions", lineNumber: 2 },
    ],
    [null, { side: "additions", lineNumber: 0 }],
  ])("is under the last line, or over them all: %j", (span, place) => {
    expect(placedUnder({ kind: "writing", at: at("a.ts", 0), span }, LINES)).toEqual(place);
  });
});
