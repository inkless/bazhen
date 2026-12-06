// Run as `node scripts/falsify-serve.ts --serve`, it reads TypeScript for the Rust falsify: one
// JSON request a line on stdin, one answer a line on stdout (`answer`).
import { isMain } from "./is-main.ts";
import { codeTokens, testCalls, testLiterals } from "./test-calls.ts";

/** What `answer` reads a request with. */
export const READERS = { testCalls, codeTokens, testLiterals };

/**
 * `found` as JSON, each string in it with a lone surrogate made U+FFFD, as a test title or a
 * failure message may hold one. `JSON.stringify` writes it as an escape no strict JSON reader
 * takes, and two titles differing only in one read alike.
 */
function wellFormed(found: unknown): string {
  return JSON.stringify(found, (_key, value: unknown) =>
    typeof value === "string" ? value.toWellFormed() : value,
  );
}

/**
 * The answer to one request: `{"calls": source}`, `{"tokens": source}` or
 * `{"literals": source, "title": title}`, answered `{"ok": …}` with what `testCalls`, `codeTokens`
 * or `testLiterals` read, or `{"unreadable": why}`. A request of no such shape, or one whose reader
 * throws, is answered `{"refused": why}`, so the caller fails rather than reading it as a file with
 * no tests, and the server goes on to the next request.
 */
export function answer(line: string, read: typeof READERS = READERS): string {
  let request: unknown;
  try {
    request = JSON.parse(line);
  } catch {
    return wellFormed({ refused: "the request isn't JSON" });
  }
  const field = (key: string): unknown =>
    typeof request === "object" && request !== null ? Reflect.get(request, key) : undefined;
  const [calls, tokens, literals, title] = ["calls", "tokens", "literals", "title"].map(field);
  let found: unknown;
  try {
    if (typeof calls === "string") found = read.testCalls(calls);
    else if (typeof tokens === "string") found = read.codeTokens(tokens);
    else if (typeof literals === "string" && typeof title === "string") {
      found = read.testLiterals(literals, title);
    } else {
      return wellFormed({ refused: "the request is none of calls, tokens or literals" });
    }
  } catch (error) {
    return wellFormed({ refused: `reading it threw: ${String(error)}` });
  }
  return wellFormed(typeof found === "string" ? { unreadable: found } : { ok: found });
}

/**
 * Answers each request line of `input` through `write`, a line each. A line ends only at `\n`:
 * JSON may hold U+2028 and U+2029 unescaped, which readline would take for line ends.
 */
export async function serve(
  input: AsyncIterable<string>,
  write: (line: string) => void,
): Promise<void> {
  let pending = "";
  for await (const chunk of input) {
    pending += chunk;
    let end = pending.indexOf("\n");
    while (end !== -1) {
      write(`${answer(pending.slice(0, end))}\n`);
      pending = pending.slice(end + 1);
      end = pending.indexOf("\n");
    }
  }
  if (pending !== "") write(`${answer(pending)}\n`);
}

if (isMain(import.meta) && process.argv.slice(2).join(" ") === "--serve") {
  process.stdin.setEncoding("utf8");
  await serve(process.stdin, (line) => process.stdout.write(line));
}
