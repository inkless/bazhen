// What falsify reads of TypeScript beyond each file's test calls, read here so the Rust falsify
// never re-implements JavaScript: `scripts/falsify-serve.ts` answers it with these.
import { codeTokens, type TestCall, testCalls } from "./test-calls.ts";

/** A source's test calls, each title with a lone surrogate read as U+FFFD, as falsify reads one. */
function callsOf(source: string): TestCall[] | string {
  const calls = testCalls(source);
  if (typeof calls === "string") return calls;
  return calls.map((call) => ({ ...call, title: call.title?.toWellFormed() }));
}

/** A call's tokens from `it`/`test` to its closing `)`, its title's as `"\0"`: none for a body
 * that isn't a JSON list of them. */
function bodyTokens(call: TestCall): string[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(call.body);
  } catch {
    return [];
  }
  return Array.isArray(parsed)
    ? parsed.filter((token): token is string => typeof token === "string")
    : [];
}

/**
 * Whether vitest titles each of the call's cases from its title: its chain, before the call that
 * takes the title, has an `.each` or a `.for` outside any brackets, as
 * `it.concurrent.each(rows)("t %s", f)` has. No result of the run then has the title as written,
 * so the test is found by none.
 */
export function titlesEachCase(call: TestCall): boolean {
  let depth = 0;
  let member = false;
  for (const token of bodyTokens(call)) {
    if (token === "\0") break;
    if (token === "(" || token === "[" || token === "{") depth += 1;
    else if (token === ")" || token === "]" || token === "}") depth = Math.max(depth - 1, 0);
    else if ((token === "each" || token === "for") && member && depth === 0) return true;
    member = depth === 0 && (token === "." || token === "?.");
  }
  return false;
}

/** What a test is counted by: its title, or the tokens of one that can't be read. */
const countedBy = (call: TestCall) => call.title ?? `\0${call.titleTokens}`;

/** A file's new tests: each title, `null` for any whose title can't be read. */
export type NewTests = { titles: (string | null)[]; formatted: string[] };

/**
 * The tests a test file has more of at HEAD than at the base (`undefined` for a file the base
 * hasn't), read from both sides' test calls, so a test that only moved, or whose body or layout
 * changed under its title, isn't new. A test whose title can't be read counts by its title's
 * tokens, and the new ones are one `null`. A new title a new call titles each case from is
 * `formatted` too. A side that can't be read is why, as falsify words it.
 */
export function newTests(base: string | undefined, head: string): NewTests | string {
  const before = base === undefined ? [] : callsOf(base);
  if (typeof before === "string") return `the base's copy has ${before}`;
  const after = callsOf(head);
  if (typeof after === "string") return `HEAD's copy has ${after}`;
  const left = new Map<string, number>();
  for (const call of before) left.set(countedBy(call), (left.get(countedBy(call)) ?? 0) + 1);
  const titles = new Set<string | null>();
  const formatted = new Set<string>();
  for (const call of after) {
    const count = left.get(countedBy(call)) ?? 0;
    left.set(countedBy(call), count - 1);
    if (count > 0) continue;
    titles.add(call.title ?? null);
    if (call.title !== undefined && titlesEachCase(call)) formatted.add(call.title);
  }
  return { titles: [...titles], formatted: [...formatted] };
}

/** Whether a test's call in `source`, under `title`, is written with `.fails`. */
export function failsTest(source: string, title: string): boolean {
  const calls = callsOf(source);
  if (typeof calls === "string") return false;
  return calls.some((call) => {
    if (call.title !== title) return false;
    const tokens = bodyTokens(call);
    return tokens.slice(0, Math.max(tokens.indexOf("("), 0)).includes("fails");
  });
}

/**
 * Whether `after` holds code `before` doesn't: other tokens, comments and layout aside, or, for a
 * file that isn't TypeScript the scanner can read, other text once whitespace is gone. A break
 * that changes neither leaves the code it claims to break as it was.
 */
export function changesCode(before: string, after: string): boolean {
  const [was, now] = [codeTokens(before), codeTokens(after)];
  if (typeof was === "string" || typeof now === "string") {
    return before.replaceAll(/\s+/g, "") !== after.replaceAll(/\s+/g, "");
  }
  return was.length !== now.length || was.some((token, i) => token !== now[i]);
}
