// Run as `node scripts/falsify-serve.ts --serve`, it reads TypeScript for the Rust falsify: one
// JSON request a line on stdin, one answer a line on stdout (`answer`).
import { isMain } from "./is-main.ts";
import {
  changesCode,
  corpusCases,
  type FileSides,
  failsTest,
  fileRefs,
  manifestNames,
  newTests,
  readListing,
  readReport,
  workspaceExports,
} from "./falsify-read.ts";
import { testCalls, testLiterals } from "./test-calls.ts";

/** What `answer` reads a request with. */
export const READERS = {
  testCalls,
  testLiterals,
  newTests,
  failsTest,
  changesCode,
  fileRefs,
  workspaceExports,
  manifestNames,
  corpusCases,
  readReport,
  readListing,
};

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

type Field = (key: string) => unknown;
const text = (value: unknown): value is string => typeof value === "string";
const isTexts = (value: unknown): value is Record<string, string> =>
  typeof value === "object" &&
  value !== null &&
  !Array.isArray(value) &&
  Object.values(value).every(text);
const orNull = (value: unknown) => value === null || text(value);
const isSides = (value: unknown): value is FileSides =>
  typeof value === "object" &&
  value !== null &&
  text(Reflect.get(value, "file")) &&
  ["base", "head", "counterpart"].every((key) => orNull(Reflect.get(value, key)));
const isOlds = (value: unknown): value is Record<string, FileSides> =>
  typeof value === "object" &&
  value !== null &&
  !Array.isArray(value) &&
  Object.values(value).every(isSides);
const isPair = (value: unknown): value is [string, string] =>
  Array.isArray(value) && value.length === 2 && value.every(text);

/**
 * Each request a reader answers: its kind, the field that names it, and what it reads, or
 * `undefined` for a request of that kind whose other fields aren't what it takes.
 */
const KINDS: [string, (field: Field, read: typeof READERS) => unknown][] = [
  [
    "calls",
    (field, read) => {
      const source = field("calls");
      return text(source) ? read.testCalls(source) : undefined;
    },
  ],
  [
    "literals",
    (field, read) => {
      const [source, title] = [field("literals"), field("title")];
      return text(source) && text(title) ? read.testLiterals(source, title) : undefined;
    },
  ],
  [
    "newTests",
    (field, read) => {
      const [head, base] = [field("newTests"), field("base")];
      if (!text(head) || !(base === null || text(base))) return undefined;
      return read.newTests(base ?? undefined, head);
    },
  ],
  [
    "failsTest",
    (field, read) => {
      const [source, title] = [field("failsTest"), field("title")];
      return text(source) && text(title) ? read.failsTest(source, title) : undefined;
    },
  ],
  [
    "changesCode",
    (field, read) => {
      const [before, after] = [field("changesCode"), field("after")];
      return text(before) && text(after) ? read.changesCode(before, after) : undefined;
    },
  ],
  [
    "refs",
    (field, read) => {
      const [source, path] = [field("refs"), field("path")];
      return text(source) && text(path) ? read.fileRefs(path, source) : undefined;
    },
  ],
  [
    "exports",
    (field, read) => {
      const manifests = field("exports");
      const pairs = Array.isArray(manifests) ? manifests.filter(isPair) : [];
      return Array.isArray(manifests) && pairs.length === manifests.length
        ? read.workspaceExports(pairs)
        : undefined;
    },
  ],
  [
    "corpusCases",
    (field, read) => {
      const [head, base, olds] = [field("corpusCases"), field("base"), field("olds")];
      return isTexts(head) && isTexts(base) && isOlds(olds)
        ? read.corpusCases(base, head, olds)
        : undefined;
    },
  ],
  [
    "report",
    (field, read) => {
      const [report, records] = [field("report"), field("records")];
      return text(report) && text(records) ? read.readReport(report, records) : undefined;
    },
  ],
  [
    "listing",
    (field, read) => {
      const [listing, roots] = [field("listing"), field("roots")];
      return text(listing) && Array.isArray(roots) && roots.every(text)
        ? read.readListing(listing, roots)
        : undefined;
    },
  ],
  [
    "manifestNames",
    (field, read) => {
      const manifest = field("manifestNames");
      return text(manifest) ? read.manifestNames(manifest) : undefined;
    },
  ],
];

/**
 * The answer to one request: an object whose field named for its kind, one of `KINDS`, holds
 * the source, with the kind's other fields,
 * answered `{"ok": …}` with what its reader read, or `{"unreadable": why}`. A request of no such
 * shape, or one whose reader throws, is answered `{"refused": why}`, so the caller fails rather
 * than reading it as a file with no tests, and the server goes on to the next request.
 */
export function answer(line: string, read: typeof READERS = READERS): string {
  let request: unknown;
  try {
    request = JSON.parse(line);
  } catch {
    return wellFormed({ refused: "the request isn't JSON" });
  }
  const field: Field = (key) =>
    typeof request === "object" && request !== null ? Reflect.get(request, key) : undefined;
  const kind = KINDS.find(([name]) => field(name) !== undefined);
  let found: unknown;
  try {
    found = kind?.[1](field, read);
  } catch (error) {
    return wellFormed({ refused: `reading it threw: ${String(error)}` });
  }
  if (found === undefined) {
    return wellFormed({
      refused: `the request is none of ${KINDS.map(([name]) => name).join(", ")}`,
    });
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
