// falsify's own vitest reporter. vitest's JSON reporter writes only when the run ends, so a run
// stopped at falsify's cap leaves no report and no verdict for any of its tests. This one appends
// a line to the file RESULTS_FILE_ENV names as each test module is collected, each test finishes
// and each module ends, and `partialReport()` reads what a stopped run left into the JSON
// report's shape, giving each finished test the verdict the full report would have.
//
// A reporter hears of a result only when the worker sends it. A worker sends its updates through
// a 100 ms throttle that reads Date.now() while its timer runs on a coarser monotonic clock, so a
// deferred send often finds 100 ms or less has passed and isn't tried again: what it holds waits
// for the worker's first update more than 100 ms after its last send. A test that ends within
// 100 ms of that send, followed by one that runs until the run is stopped, may go unrecorded, and
// stays INVALID.
//
// A write that fails stops the record rather than throwing: vitest doesn't catch a throw from
// onTestModuleCollected, which would fail collection and change the JSON report's verdicts. The
// lines it misses leave their tests INVALID.
//
// falsify loads it from beside itself, not from its worktree, which may have reverted it.

import { appendFileSync } from "node:fs";
import { stripVTControlCharacters } from "node:util";
import type { Reporter, TestCase, TestModule } from "vitest/node";

/** vitest's JSON report, as far as falsify reads it. */
export type VitestReport = {
  testResults: {
    name: string;
    message?: string;
    assertionResults: {
      title: string;
      status: string;
      failureMessages: string[];
      /** Where the call that made the test is, with `includeTaskLocation`. */
      location?: { line: number } | null;
    }[];
  }[];
};

export const RESULTS_FILE_ENV = "BZ_FALSIFY_RESULTS_FILE";
/** The status of a collected test with no result: the JSON report's, for a test still running. */
export const UNFINISHED = "pending";

/** A collected test, on the line vitest places its call at, or `null` for none. */
type CollectedTest = { id: string; title: string; line: number | null };

type Line =
  | { kind: "collected"; file: string; tests: CollectedTest[] }
  | { kind: "result"; file: string; id: string; status: string; failureMessages: string[] }
  | { kind: "ended"; file: string; message: string };

export default class FalsifyReporter implements Reporter {
  readonly #file: string;
  #broken = false;

  constructor() {
    const file = process.env[RESULTS_FILE_ENV];
    if (file === undefined || file === "") {
      throw new Error(`falsify's reporter needs ${RESULTS_FILE_ENV} to name the file it writes`);
    }
    this.#file = file;
  }

  #write(line: Line): void {
    if (this.#broken) return;
    try {
      appendFileSync(this.#file, `${JSON.stringify(line)}\n`);
    } catch {
      this.#broken = true;
    }
  }

  onTestModuleCollected(module: TestModule): void {
    const tests = [...module.children.allTests()].map((t) => ({
      id: t.id,
      title: t.name,
      line: t.location?.line ?? null,
    }));
    this.#write({ kind: "collected", file: module.moduleId, tests });
  }

  onTestCaseResult(test: TestCase): void {
    const result = test.result();
    this.#write({
      kind: "result",
      file: test.module.moduleId,
      id: test.id,
      status: result.state,
      failureMessages: (result.errors ?? []).map((e) => e.stack || e.message),
    });
  }

  onTestModuleEnd(module: TestModule): void {
    this.#write({
      kind: "ended",
      file: module.moduleId,
      message: module.errors()[0]?.message ?? "",
    });
  }
}

const isString = (value: unknown): value is string => typeof value === "string";
const isStrings = (value: unknown): value is string[] =>
  Array.isArray(value) && value.every(isString);
const field = (value: unknown, key: string): unknown =>
  typeof value === "object" && value !== null
    ? Object.entries(value).find(([k]) => k === key)?.[1]
    : undefined;

/** The most a line can be: falsify's Rust reads one as a `u32`. */
const MAX_LINE = 0xffff_ffff;

/**
 * `value` as a line from 1, or null for anything else: a test placed nowhere is still judged, by
 * its title, so a line that can't be read leaves it unplaced rather than unread.
 */
export const lineOrNull = (value: unknown): number | null =>
  typeof value === "number" && Number.isInteger(value) && value > 0 && value <= MAX_LINE
    ? value
    : null;

function testsOf(value: unknown): CollectedTest[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const tests = value.map((t: unknown) => ({
    id: field(t, "id"),
    title: field(t, "title"),
    line: field(t, "line"),
  }));
  return tests.every((t) => isString(t.id) && isString(t.title))
    ? tests.map((t) => ({ id: String(t.id), title: String(t.title), line: lineOrNull(t.line) }))
    : undefined;
}

function lineOf(text: string): Line | undefined {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return undefined;
  }
  const file = field(value, "file");
  if (!isString(file)) return undefined;
  const kind = field(value, "kind");
  if (kind === "collected") {
    const tests = testsOf(field(value, "tests"));
    return tests && { kind, file, tests };
  }
  if (kind === "result") {
    const [id, status, failureMessages] = ["id", "status", "failureMessages"].map((k) =>
      field(value, k),
    );
    return isString(id) && isString(status) && isStrings(failureMessages)
      ? { kind, file, id, status, failureMessages }
      : undefined;
  }
  const message = field(value, "message");
  return kind === "ended" && isString(message) ? { kind, file, message } : undefined;
}

/**
 * What a run's reporter lines say, as a vitest JSON report. Only lines ended by a newline count:
 * a run killed mid-write leaves its last one cut short. A collected test with no result is
 * `pending`, and every collected test is kept, so a title two tests share still matches none.
 * A result for a test no collected line names is dropped. Each of these leaves the test with no
 * verdict.
 */
export function partialReport(text: string): VitestReport {
  const suites = new Map<string, VitestReport["testResults"][number]>();
  const byId = new Map<string, { file: string; index: number }>();
  const suiteOf = (file: string) => {
    const known = suites.get(file);
    if (known !== undefined) return known;
    const suite = { name: file, message: "", assertionResults: [] };
    suites.set(file, suite);
    return suite;
  };
  const complete = text.slice(0, text.lastIndexOf("\n") + 1);
  for (const raw of complete.split("\n")) {
    const line = lineOf(raw);
    if (line === undefined) continue;
    if (line.kind === "collected") {
      const suite = suiteOf(line.file);
      for (const t of line.tests) {
        byId.set(t.id, { file: line.file, index: suite.assertionResults.length });
        suite.assertionResults.push({
          title: t.title,
          status: UNFINISHED,
          failureMessages: [],
          location: t.line === null ? null : { line: t.line },
        });
      }
    } else if (line.kind === "result") {
      const at = byId.get(line.id);
      const test =
        at?.file === line.file ? suites.get(at.file)?.assertionResults[at.index] : undefined;
      if (test === undefined) continue;
      test.status = line.status;
      test.failureMessages = line.failureMessages;
    } else {
      suiteOf(line.file).message = line.message;
    }
  }
  return { testResults: [...suites.values()] };
}

export function isReport(value: unknown): value is VitestReport {
  return (
    typeof value === "object" &&
    value !== null &&
    Array.isArray((value as { testResults?: unknown }).testResults)
  );
}

// The verdict the rail gives a test from a report, and the line it prints of what failed it, as
// falsify's server reads them for the rail (falsify-read.ts's readReport).

export type Outcome = "KILLED" | "SURVIVED" | "INVALID";

/** The report's one result for the test, or undefined when it has none or several. */
function resultOf(report: VitestReport, file: string, title: string) {
  const suite = report.testResults.find((r) => r.name.endsWith(file));
  const matches = suite?.assertionResults.filter((a) => a.title === title) ?? [];
  return matches.length === 1 ? matches[0] : undefined;
}

type Result = VitestReport["testResults"][number]["assertionResults"][number];

/** A test's verdict by its own result: SURVIVED when it passed, KILLED when it failed but for a
 * timeout, and INVALID for a timeout or a skip. */
export function outcomeOf(test: Result): Outcome {
  if (test.status === "passed") return "SURVIVED";
  if (test.failureMessages.some((m) => /Test timed out/.test(m))) return "INVALID";
  return test.status === "failed" ? "KILLED" : "INVALID";
}

export function classify(report: VitestReport, file: string, title: string): Outcome {
  const test = resultOf(report, file, title);
  return test === undefined ? "INVALID" : outcomeOf(test);
}

const PRINTED_LINE_MAX = 300;

/**
 * What a line falsify prints leaves out, each made a space: a control character, a bidirectional
 * mark, and Unicode's line and paragraph separators, as `unprintable` in
 * crates/bazhen-falsify/src/text.rs.
 */
const UNPRINTABLE = /[\p{Cc}\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069\u2028\u2029]/gu;

/**
 * The line with each GitHub Actions workflow command it holds escaped with a \: a :: it starts
 * with after any spaces, and the older ##[ wherever it is, as `defused` in
 * crates/bazhen-falsify/src/text.rs.
 */
function defused(line: string): string {
  const escaped = line.replaceAll("##[", "#\\#[");
  const command = escaped.trimStart();
  return command.startsWith("::")
    ? `${escaped.slice(0, escaped.length - command.length)}\\${command}`
    : escaped;
}

/**
 * The lines of what a test said, safe to print: terminal escapes dropped, each other unprintable
 * character a space, since one left in, a lone \r above all, could overwrite the line in a
 * terminal, start one the Actions runner reads, or show it out of order, and each workflow
 * command escaped.
 */
const printableLines = (text: string): string[] =>
  stripVTControlCharacters(text)
    .split("\n")
    .map((line) => defused(line.replace(UNPRINTABLE, " ")));

/** The line cut short between graphemes, so a character is never cut in two. */
function clipped(line: string): string {
  const chars = Array.from(new Intl.Segmenter().segment(line), (s) => s.segment);
  return chars.length > PRINTED_LINE_MAX
    ? `${chars.slice(0, PRINTED_LINE_MAX - 1).join("")}…`
    : line;
}

/**
 * The first line of what failed the test: its first failure message's, or, where it has none, its
 * file's, as a file that fails to load has. Undefined when neither says anything.
 */
export function failureLine(report: VitestReport, file: string, title: string): string | undefined {
  const messages = [
    resultOf(report, file, title)?.failureMessages[0],
    report.testResults.find((r) => r.name.endsWith(file))?.message,
  ];
  for (const message of messages) {
    const line = firstLine(message);
    if (line !== undefined) return line;
  }
  return undefined;
}

/** The first line of `message` with anything printed on it, clipped; undefined for none. */
export function firstLine(message: string | undefined): string | undefined {
  const line = printableLines(message ?? "")
    .map((l) => l.trim())
    .find((l) => l !== "");
  return line === undefined ? undefined : clipped(line);
}
