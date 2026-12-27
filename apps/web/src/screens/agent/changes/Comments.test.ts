// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import type { Quoted } from "../../../subjects/comments.ts";
import { buttons, clear, draw } from "../page.fixture.ts";
import type { Sending } from "./sending.ts";
import { CommentField, CommentNote, CommentsBar } from "./Comments.tsx";

afterEach(clear);

const nothing = () => undefined;

const AT: Quoted = {
  repository: "/lark",
  path: "a.ts",
  first: { side: "additions", line: 4 },
  last: { side: "additions", line: 8 },
  quote: ["+a", "+b", "+c", "+d", "+e"],
  before: [],
  after: [],
  alike: { nth: 0, of: 1 },
};

const field = (text: string, editing: number | null = null) =>
  draw(CommentField, {
    draft: { at: AT, text, editing },
    now: AT,
    isRead: true,
    asked: 1,
    takesFocus: () => true,
    onWrite: nothing,
    onAdd: nothing,
    onCancel: nothing,
  }).box;

describe("CommentField", () => {
  it.each([
    ["a new comment", null, "Add comment"],
    ["one gathered before", 3, "Save comment"],
  ])("says what its button does to %s", (_, editing, label) => {
    field("Why?", editing);
    expect(buttons().map((of) => of.textContent)).toEqual(["Cancel", label]);
  });

  it("can't gather a blank comment", () => {
    field(" ");
    expect(buttons().map((of) => of.hasAttribute("disabled"))).toEqual([false, true]);
  });
});

describe("CommentNote", () => {
  it("quotes the first of its lines once they are gone, and counts the rest", () => {
    const { box } = draw(CommentNote, {
      comment: { id: 1, at: AT, text: "Why?" },
      now: null,
      isRead: true,
      onEdit: nothing,
      onRemove: nothing,
    });
    expect([...box.querySelectorAll(".changes-gone > *")].map((of) => of.textContent)).toEqual([
      "These lines have changed",
      "+a\n+b\n+c",
      "and 2 more lines",
    ]);
  });
});

const READY: Sending = { label: "@LK-214", send: null, isOff: false, why: null, onSend: nothing };

describe("CommentsBar", () => {
  it.each([
    [2, true, "2 comments"],
    [
      0,
      false,
      "This browser couldn't save your comments. They are lost when you close or reload this page.",
    ],
  ])("counts %i comments, and says so where they aren't stored", (count, isKept, words) => {
    expect(
      draw(CommentsBar, { count, isKept, sending: READY }).box.querySelector("[role=status]")
        ?.textContent,
    ).toBe(words);
  });
});
