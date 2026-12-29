import type { BackgroundItem } from "@bazhen/protocol/web";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type BackgroundCount, dueAt, inShort, leftRunning } from "./background.ts";

const at = (day: number, hour: number) => new Date(2026, 11, day, hour, 20);
const NOW = at(20, 9).getTime();
const LATER = at(20, 10).toISOString();

const Format = Intl.DateTimeFormat;

/** The formats of a person whose clock and words are `locale`'s. */
function readBy(locale: string) {
  vi.spyOn(Intl, "DateTimeFormat").mockImplementation(function (_, options) {
    return new Format(locale, options);
  });
}

beforeEach(() => readBy("en-GB"));
afterEach(() => vi.restoreAllMocks());

const left = (over: Partial<BackgroundCount>): BackgroundCount => ({
  running: 0,
  kind: null,
  jobs: 0,
  nextJobAt: null,
  ...over,
});

/** `said` with every space a plain one. */
const plain = (said: readonly string[]) => said.map((text) => text.replace(/\s/g, " "));

const item = (kind: BackgroundItem["kind"], nextAt: string | null = null): BackgroundItem => ({
  id: "b1",
  kind,
  title: null,
  command: null,
  nextAt,
  repeats: false,
});

describe("dueAt", () => {
  it("says a time by the person's own clock, with its day only where that isn't today", () => {
    const due = [at(20, 14), at(21, 9), at(29, 14)].map((date) => dueAt(date.toISOString(), NOW));
    readBy("en-US");
    expect(plain([...due, dueAt(at(20, 14).toISOString(), NOW)])).toEqual([
      "14:20",
      "Mon 09:20",
      "29 Dec, 14:20",
      "2:20 PM",
    ]);
  });
});

describe("leftRunning", () => {
  it("follows an idle agent's word with what runs, by its kind where all are one", () => {
    const said = [
      left({ running: 1, kind: "shell" }),
      left({ running: 2, kind: "monitor", jobs: 1, nextJobAt: LATER }),
      left({ running: 3 }),
      left({ running: 1, kind: "other" }),
    ].map((all) => leftRunning(all, "idle", NOW));
    expect(plain(said)).toEqual([
      ", 1 shell running",
      ", 2 monitors running",
      ", 3 running",
      ", 1 running",
    ]);
  });

  it("says when the next job is due where nothing runs", () => {
    const said = [
      left({ jobs: 1, nextJobAt: LATER }),
      left({ jobs: 2, nextJobAt: LATER }),
      left({ jobs: 1, nextJobAt: at(21, 9).toISOString() }),
      left({ jobs: 1 }),
    ].map((all) => leftRunning(all, "idle", NOW));
    expect(plain(said)).toEqual([
      ", job at 10:20",
      ", next job at 10:20",
      ", job on Mon",
      ", 1 job",
    ]);
  });

  it("says beside working what runs, never a job, and nothing beside any other word", () => {
    const shell = left({ running: 1, kind: "shell", jobs: 1, nextJobAt: LATER });
    const said = ["working", "needs you", "failing"].map((word) => leftRunning(shell, word, NOW));
    const job = leftRunning(left({ jobs: 1, nextJobAt: LATER }), "working", NOW);
    const none = ["idle", "working"].map((word) => leftRunning(null, word, NOW));
    expect(plain([...said, job, ...none])).toEqual([", 1 shell running", "", "", "", "", ""]);
  });
});

describe("inShort", () => {
  it("counts each kind apart, the jobs last with when the first is due", () => {
    const items = [
      item("job", at(21, 9).toISOString()),
      item("shell"),
      item("other"),
      item("job", LATER),
      item("shell"),
    ];
    expect(plain([inShort(items, NOW), inShort([item("monitor"), item("job")], NOW)])).toEqual([
      "2 shells, 1 task, 2 jobs, next at 10:20",
      "1 monitor, 1 job",
    ]);
  });

  it("lets a row end after a kind, never between a number and its word", () => {
    const said = inShort([item("shell"), item("shell"), item("monitor"), item("job")], NOW);
    expect(said.split(" ")).toEqual(["2\u00a0shells,", "1\u00a0monitor,", "1\u00a0job"]);
  });
});
