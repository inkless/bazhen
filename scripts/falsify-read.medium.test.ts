import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { readListing, readReport } from "./falsify-read.ts";
import { answer } from "./falsify-serve.ts";

let dir = "";
afterEach(() => {
  if (dir !== "") rmSync(dir, { recursive: true, force: true });
  dir = "";
});

/** A new folder holding each of `files`, by name. */
function folder(files: Record<string, string | Buffer>): string {
  dir = mkdtempSync(join(tmpdir(), "bz-falsify-read-"));
  for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, name), text);
  return dir;
}

const result = (title: string, status: string, ...failureMessages: string[]) => ({
  title,
  status,
  failureMessages,
  location: null as { line: number; column: number } | null,
});
const report = (...assertionResults: ReturnType<typeof result>[]) =>
  JSON.stringify({ testResults: [{ name: "/w/a.test.ts", assertionResults }] });

describe("readReport", () => {
  it("says why a report is missing, unreadable or not JSON", () => {
    const at = folder({ "bad.json": Buffer.from([0x7b, 0xff, 0x7d]), "bom.json": "﻿{}" });
    mkdirSync(join(at, "dir.json"));
    const written = (name: string) => readReport(join(at, name), join(at, "none")).written;
    expect(["none.json", "dir.json", "bad.json", "bom.json"].map(written)).toEqual([
      "missing",
      { unreadable: "EISDIR" },
      "notJson",
      "notJson",
    ]);
  });

  it("reads only a report of suites and their results", () => {
    const not = [
      [],
      {},
      { testResults: {} },
      { testResults: [{ name: "a" }] },
      { testResults: [{ name: 1, assertionResults: [] }] },
      { testResults: [{ name: "a", assertionResults: [{ title: "t", status: "passed" }] }] },
    ].map((value, i): [string, string] => [`not${i}.json`, JSON.stringify(value)]);
    const at = folder({ ...Object.fromEntries(not), "empty.json": '{"testResults":[]}' });
    expect(
      [...not.map(([name]) => name), "empty.json"].map(
        (name) => readReport(join(at, name), join(at, "none")).whole,
      ),
    ).toEqual([null, null, null, null, null, null, []]);
  });

  it("judges each test by its own result and gives the first line of what failed it", () => {
    const at = folder({
      "r.json": report(
        result("passes", "passed"),
        result("fails", "failed", "\n  \u001b[31mexpected 1\u001b[39m\r\n  at x", "second"),
        result("times out", "failed", "Error: Test timed out in 5000ms."),
        result("skipped", "skipped"),
        { ...result("placed", "passed"), location: { line: 7, column: 3 } },
        result(
          "own",
          "failed",
          "  AssertionError: x\n    at node:internal/x:1:1\n    at /w/node_modules/v/x.js:1:1\n    at /w/a.test.ts:3:5",
          "AssertionError [ERR_ASSERTION]: false == true\n    at /w/a.test.ts:1:1",
          "AssertionErrors\n    at /w/a.test.ts:1:1",
          "Error: y\n    at /w/a.test.ts:1:1",
          "AssertionError: z",
        ),
      ),
    });
    const tests = readReport(join(at, "r.json"), join(at, "none")).whole?.[0]?.tests;
    expect(
      tests?.map((t) => [t.title, t.outcome, t.failureLine, t.assertionFrames, t.line]),
    ).toEqual([
      ["passes", "SURVIVED", null, [], null],
      ["fails", "KILLED", "expected 1", [], null],
      ["times out", "INVALID", "Error: Test timed out in 5000ms.", [], null],
      ["skipped", "INVALID", null, [], null],
      ["placed", "SURVIVED", null, [], 7],
      ["own", "KILLED", "AssertionError: x", ["/w/a.test.ts", "/w/a.test.ts", null], null],
    ]);
  });

  it("reads what the reporter recorded of a run that left no report, lone surrogates and all", () => {
    const records = [
      {
        kind: "collected",
        file: "/w/a.test.ts",
        tests: [{ id: "1", title: "t\ud800", line: 4 }],
      },
      { kind: "result", file: "/w/a.test.ts", id: "1", status: "failed", failureMessages: ["no"] },
      { kind: "ended", file: "/w/b.test.ts", message: "\n Error: failed to load" },
    ];
    const at = folder({
      "r.json": "{",
      "records.jsonl": `${records.map((r) => JSON.stringify(r)).join("\n")}\n{"kind":`,
    });
    expect(readReport(join(at, "r.json"), join(at, "records.jsonl"))).toEqual({
      written: "notJson",
      whole: null,
      recorded: [
        {
          name: "/w/a.test.ts",
          messageLine: null,
          tests: [
            {
              title: "t\ud800",
              status: "failed",
              outcome: "KILLED",
              failureLine: "no",
              assertionFrames: [],
              line: 4,
            },
          ],
        },
        { name: "/w/b.test.ts", messageLine: "Error: failed to load", tests: [] },
      ],
    });
  });
});

describe("readListing", () => {
  it("names each project's files from the worktree, and refuses any other", () => {
    const listings = {
      "ok.json": [
        { file: "/w/a.test.ts", projectName: "unit" },
        { file: "/real/w/tests/api/b.test.ts", projectName: "api" },
        { file: "/w/c.test.ts", projectName: "unit" },
      ],
      "outside.json": [{ file: "/x/a.test.ts", projectName: "unit" }],
      "unnamed.json": [{ file: "/w/a.test.ts" }],
      "object.json": {},
      "prefix.json": [{ file: "/wx/a.test.ts", projectName: "unit" }],
    };
    const at = folder(
      Object.fromEntries(Object.entries(listings).map(([k, v]) => [k, JSON.stringify(v)])),
    );
    expect(
      [...Object.keys(listings), "none.json"].map((name) =>
        readListing(join(at, name), ["/w", "/real/w"]),
      ),
    ).toEqual([
      {
        written: "json",
        projects: [
          ["unit", ["a.test.ts", "c.test.ts"]],
          ["api", ["tests/api/b.test.ts"]],
        ],
      },
      { written: "json", projects: null },
      { written: "json", projects: null },
      { written: "json", projects: null },
      { written: "json", projects: null },
      { written: "missing", projects: null },
    ]);
  });
});

/** The server's answer to `request`, parsed. */
const asked = (request: unknown) => JSON.parse(answer(JSON.stringify(request))) as unknown;

describe("answer", () => {
  it("answers what a run or a listing left, reading each when asked", () => {
    const at = folder({ "l.json": "[]" });
    const first = asked({ report: join(at, "r.json"), records: join(at, "r.jsonl") });
    writeFileSync(join(at, "r.json"), '{"testResults":[]}');
    expect([
      first,
      asked({ report: join(at, "r.json"), records: join(at, "r.jsonl") }),
      asked({ listing: join(at, "l.json"), roots: [at] }),
    ]).toEqual([
      { ok: { written: "missing", whole: null, recorded: [] } },
      { ok: { written: "json", whole: [], recorded: [] } },
      { ok: { written: "json", projects: [] } },
    ]);
  });
});
