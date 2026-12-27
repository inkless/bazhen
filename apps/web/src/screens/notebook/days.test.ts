import { describe, expect, it } from "vitest";
import { foundFile, foundTask } from "../../subjects/search.fixture.ts";
import { on } from "../../subjects/written.fixture.ts";
import type { Written } from "../../subjects/written.ts";
import { daysOf } from "./days.ts";

const NOW = new Date(2026, 11, 26, 19, 9).getTime();
const LAST = { now: NOW, goesOn: false };

type File = readonly [path: string, says?: string | null, at?: string];

/** The task LK-`n`, last written `at`, with `files`, of `fileCount` in all. */
const task = (
  at: string | null,
  n: number,
  files: readonly File[] = [["a.md"]],
  fileCount = files.length,
): Written => ({
  isCut: false,
  result: foundTask(n, `Task ${n}`, "name", {
    at,
    files: files.map(([path, says = null, modifiedAt = on(26, 1)]) => ({
      ...foundFile(`tasks/LK-${n}`, path, says),
      modifiedAt,
    })),
    fileCount,
  }),
});

const saidOf = (files: readonly File[], fileCount?: number) => {
  const [day] = daysOf([task(on(26, 9), 1, files, fileCount)], LAST);
  return day?.rows.map(({ pages, others }) => [pages.map(({ says }) => says), others])[0];
};

/** Each day with the numbers of its tasks drawn, and how many it has. */
const drawn = (...given: Parameters<typeof daysOf>) =>
  daysOf(...given).map(({ name, rows, count }) => [
    name,
    rows.map(({ result }) => result.task?.shortId),
    count,
  ]);

describe("the days written", () => {
  it("are called as a person calls them", () => {
    const times = [on(26, 9), on(25, 23, 59), on(24), new Date(2025, 11, 26).toISOString()];
    const days = daysOf(
      times.map((at, n) => task(at, n + 1)),
      LAST,
    );
    expect(days.map(({ name }) => name)).toEqual([
      "Today",
      "Yesterday",
      "Thursday 24 December",
      "Friday 26 December 2025",
    ]);
  });

  it("have the tasks last written then, and count those not drawn, once all are read", () => {
    const rows = [task(on(26, 9), 1), task(on(25, 9), 2), task(on(25, 8), 3), task(null, 4)];
    const today = ["Today", ["LK-1"], 1];
    const more = { now: NOW, goesOn: true };
    expect(drawn(rows, LAST)).toEqual([today, ["Yesterday", ["LK-2", "LK-3"], 2]]);
    expect(drawn(rows, { ...LAST, most: 2 })).toEqual([today, ["Yesterday", ["LK-2"], 2]]);
    expect(drawn(rows, more)).toEqual([today, ["Yesterday", ["LK-2", "LK-3"], null]]);
    expect(drawn(rows, { ...more, most: 2 })).toEqual([today, ["Yesterday", ["LK-2"], null]]);
  });
});

describe("what was written in a task", () => {
  it("is the pages that say what they are, web pages first, then a few others by name", () => {
    expect(saidOf([["plan.md"], ["log.md", "The log"], ["map.html", "A map"], ["x.csv"]])).toEqual([
      ["A map", "The log"],
      "plan.md · 1 other file",
    ]);
  });

  it("names those beside each other before those in folders, and counts the rest", () => {
    const files: File[] = [["a/1.md"], ["1.md"], ["2.md"], ["3.md"], ["4.md"], ["5.md"]];
    expect(saidOf(files, 30)).toEqual([[], "1.md · 2.md · 3.md · 4.md · 26 other files"]);
    expect(saidOf([["a/1.md"]])).toEqual([[], "a/1.md"]);
  });

  it("leaves out what was written on an earlier day", () => {
    const old = on(25, 23, 59);
    expect(saidOf([["a.md"], ["b.md", null, old], ["c.md", "C", old]], 30)).toEqual([[], "a.md"]);
  });

  it("says pictures where all the rest are", () => {
    expect(saidOf([["a.md"], ["b.png"], ["c.webp"]])).toEqual([[], "a.md · 2 pictures"]);
    expect(saidOf([["b.png"]])).toEqual([[], "1 picture"]);
    expect(saidOf([["b.png"]], 2)).toEqual([[], "2 other files"]);
  });
});
