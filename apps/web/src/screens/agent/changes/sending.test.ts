import { expect, it } from "vitest";
import { LARK, LARK_WEB, changesOf } from "./changes.fixture.ts";
import { linesAt } from "./comments.fixture.ts";
import { sentOf } from "./sending.ts";

// How a send goes from the bar is tested on the panel, in ChangesPanel.test.ts.

const STEP = "crates/merge/src/step.rs";
const at = linesAt(LARK, STEP, 3, 4);
const said = { id: 1, at, text: "Why?" };

it("numbers a comment's lines as they are now, and as they were once they are gone", () => {
  const moved = { ...at, first: { ...at.first, line: 900 }, last: { ...at.last, line: 901 } };
  const gone = { ...moved, quote: ["+no such line"] };
  const numbers = [moved, gone].map((from) => {
    const [one] = sentOf([{ ...said, at: from }], changesOf(LARK));
    return [one?.lines.first.line, one?.lines.last.line];
  });
  expect(numbers).toEqual([
    [at.first.line, at.last.line],
    [900, 901],
  ]);
});

it("names the repository only where there are several, by its folder once it is unread", () => {
  const names = [changesOf(LARK), changesOf(LARK, LARK_WEB), changesOf(LARK_WEB)].map(
    (data) => sentOf([said], data)[0]?.repository,
  );
  expect(names).toEqual([null, "lark", "lark"]);
});
