import { array, assert, constantFrom, property } from "fast-check";
import { expect, test } from "vitest";
import { type DiffLine, changedParts, isPastComparing, lineDiff } from "./line-diff.ts";

const MARK = { same: " ", removed: "-", added: "+" } as const;

const shown = (lines: readonly DiffLine[]) => lines.map(({ kind, text }) => `${MARK[kind]}${text}`);

const side = (lines: readonly DiffLine[], without: "removed" | "added") =>
  lines
    .filter(({ kind }) => kind !== without)
    .map(({ text }) => text)
    .join("\n");

const long = (word: string) => Array.from({ length: 5000 }, (_, i) => `${word} ${i}`).join("\n");

test("a changed line shows as the old one removed, then the new one added", () => {
  expect(shown(lineDiff("#!/bin/sh\necho one\nexit", "#!/bin/sh\necho two\nexit"))).toEqual([
    " #!/bin/sh",
    "-echo one",
    "+echo two",
    " exit",
  ]);
});

test("lines kept between two changes stay unchanged", () => {
  expect(shown(lineDiff("a\nkeep\nb", "x\nkeep\ny\nz"))).toEqual([
    "-a",
    "+x",
    " keep",
    "-b",
    "+y",
    "+z",
  ]);
});

test("a line added among equal ones is the only change", () => {
  const lines = lineDiff("same\nsame", "same\nnew\nsame");
  expect(shown(lines)).toEqual([" same", "+new", " same"]);
});

test("a newline added at the end shows as a line of its own", () => {
  expect(shown(lineDiff("a", "a\n"))).toEqual([" a", "+"]);
});

test("two long texts with nothing in common still show every line of both", () => {
  const [before, after] = [long("old"), long("new")];
  const lines = lineDiff(before, after);
  expect(side(lines, "added") === before).toBe(true);
  expect(side(lines, "removed") === after).toBe(true);
});

test("only what differs counts against comparing two long texts", () => {
  const text = long("same");
  const past = [`${text}\nend`, long("other"), ""].map((after) => isPastComparing(text, after));
  expect(past).toEqual([false, true, false]);
});

test("unchanged lines far from a change are counted, not shown", () => {
  const lines = lineDiff("1\n2\n3\n4\n5\n6\n7", "1\n2\n3\nfour\n5\n6\n7");
  expect(changedParts(lines, 1)).toEqual([
    { kind: "skipped", count: 2 },
    { kind: "same", text: "3" },
    { kind: "removed", text: "4" },
    { kind: "added", text: "four" },
    { kind: "same", text: "5" },
    { kind: "skipped", count: 2 },
  ]);
});

const texts = array(constantFrom("a", "b", "c", ""), { maxLength: 12 });

test("no line of either text is lost or moved", () => {
  assert(
    property(texts, texts, (old, now) => {
      const [before, after] = [old.join("\n"), now.join("\n")];
      const lines = lineDiff(before, after);
      expect([side(lines, "added"), side(lines, "removed")]).toEqual([before, after]);
    }),
  );
});
