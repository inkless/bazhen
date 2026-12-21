// What falsify reads of TypeScript beyond each file's test calls, read here so the Rust falsify
// never re-implements JavaScript: `scripts/falsify-serve.ts` answers it with these.
import { Buffer } from "node:buffer";
import { readFileSync } from "node:fs";
import { posix } from "node:path";
import {
  firstLine,
  lineOrNull,
  type Outcome,
  outcomeOf,
  partialReport,
  type VitestReport,
} from "./falsify-reporter.ts";
import { type CorpusCase, caseContent, FROM_FORM, parseCorpus } from "./standards-corpus-cases.ts";
import {
  codeTokens,
  type Literal,
  type TestCall,
  type TestLiterals,
  testCalls,
  testLiterals,
} from "./test-calls.ts";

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

/** What a test is counted by: its title, or the tokens of one that can't be read. */
const countedBy = (call: TestCall) => call.title ?? `\0${call.titleTokens}`;

/** A file's new tests: each title, `null` for any whose title can't be read. */
export type NewTests = {
  titles: (string | null)[];
  /** Each new title, with the lines (`TestCall.lines`) of every call at HEAD that has it. */
  lines: [string, [number, number][]][];
};

/**
 * The tests a test file has more of at HEAD than at the base (`undefined` for a file the base
 * hasn't), read from both sides' test calls, so a test that only moved, or whose body or layout
 * changed under its title, isn't new. A test whose title can't be read counts by its title's
 * tokens, and the new ones are one `null`. Each new title comes with the lines of every call at
 * HEAD that has it, where a run places its results. A side that can't be read is why, as falsify
 * words it.
 */
export function newTests(base: string | undefined, head: string): NewTests | string {
  const before = base === undefined ? [] : callsOf(base);
  if (typeof before === "string") return `the base's copy has ${before}`;
  const after = callsOf(head);
  if (typeof after === "string") return `HEAD's copy has ${after}`;
  const left = new Map<string, number>();
  for (const call of before) left.set(countedBy(call), (left.get(countedBy(call)) ?? 0) + 1);
  const titles = new Set<string | null>();
  for (const call of after) {
    const count = left.get(countedBy(call)) ?? 0;
    left.set(countedBy(call), count - 1);
    if (count > 0) continue;
    titles.add(call.title ?? null);
  }
  const lines = [...titles].flatMap((title): [string, [number, number][]][] =>
    title === null
      ? []
      : [[title, after.filter((call) => call.title === title).map((call) => call.lines)]],
  );
  return { titles: [...titles], lines };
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

// Runtime imports: `import … from`/`export … from` (not `import type`), `import "…"` and
// `import("…")`. A type-only import can't change what a test does at run time.
const STATIC_IMPORT = /\b(?:import|export)\s+(type\s+)?[^;'"]*?\bfrom\s*["']([^"']+)["']/g;
const BARE_IMPORT = /\bimport\s*\(?\s*["']([^"']+)["']/g;
// A file a test runs rather than imports: `new URL("<path>", import.meta.url)`.
const FILE_URL = /\bnew\s+URL\(\s*["']([^"':]+)["']\s*,\s*import\.meta\.url\s*\)/g;
const WORKSPACE = /^(@bazhen\/[^/]+)/;
// A binary in the repository's target/, as a string or a path a URL resolves to.
const TARGET_STRING = /["'`](target\/[\w-]+\/[\w-]+)["'`]/g;
const IN_TARGET = /^target\/([\w-]+\/[\w-]+)$/;
// A source file named by its path from the repository's root, as a test that spawns it names it.
const ROOT_SOURCE = /["'`]((?:apps|packages|scripts|tests)\/[\w./-]+\.[cm]?tsx?)["'`]/g;
const NAMES_MAKEFILE = /["'`]Makefile["'`]/;
// A script that reads the standards lists itself, opening a file under standards/ by its URL.
const OPENS_STANDARDS = /\bnew\s+URL\(\s*[`"']\.\.\/standards\//;

const firsts = (source: string, pattern: RegExp, group = 1): string[] =>
  [...source.matchAll(pattern)].flatMap((m) => m[group] ?? []);

/** The paths a relative specifier in the file `from` may name, in the order node tries them. */
function namedPaths(from: string, specifier: string): string[] {
  const path = posix.join(posix.dirname(from), specifier);
  return /\.[cm]?[jt]sx?$/.test(path)
    ? [path]
    : [path, `${path}.ts`, `${path}.tsx`, `${path}/index.ts`];
}

/** An import a file makes at run time: a relative one, as the paths it may name, or a package's. */
export type Import = { relative: string[] } | { bare: string; workspace: string | null };

/** What a file names, which falsify follows: see `fileRefs`. */
export type FileRefs = {
  imports: Import[];
  binaries: string[];
  rootSources: string[];
  urls: string[];
  namesMakefile: boolean;
  opensStandards: boolean;
};

/**
 * What the file at `path`, whose text is `source`, names: what it imports at run time, in the
 * order written; the binaries in the repository's target/ it names, as `<profile>/<name>`, by a
 * string `target/<profile>/<name>` or a `new URL` resolving there (an absolute path, as a
 * fixture's `/repo/target/release/bazhen-hook`, isn't the repository's); the source files it
 * names by their path from the repository's root, as a test that spawns `apps/daemon/src/main.ts`
 * does; the files its `new URL(…, import.meta.url)`s name; whether it names the root Makefile;
 * and whether it opens a list under standards/ itself.
 */
export function fileRefs(path: string, source: string): FileRefs {
  const specifiers = [
    ...[...source.matchAll(STATIC_IMPORT)]
      .filter((m) => m[1] === undefined)
      .flatMap((m) => m[2] ?? []),
    ...firsts(source, BARE_IMPORT),
  ];
  const urls = firsts(source, FILE_URL).map((url) => posix.join(posix.dirname(path), url));
  const binaries = new Set(firsts(source, TARGET_STRING).map((s) => s.slice("target/".length)));
  for (const url of urls) {
    const binary = IN_TARGET.exec(url)?.[1];
    if (binary !== undefined) binaries.add(binary);
  }
  return {
    imports: specifiers.map((s) =>
      s.startsWith(".")
        ? { relative: namedPaths(path, s) }
        : { bare: s, workspace: WORKSPACE.exec(s)?.[1] ?? null },
    ),
    binaries: [...binaries],
    rootSources: firsts(source, ROOT_SOURCE),
    urls,
    namesMakefile: NAMES_MAKEFILE.test(source),
    opensStandards: OPENS_STANDARDS.test(source),
  };
}

/**
 * The names a crate's manifest gives, its package's and its binaries': what a binary in target/
 * may be called. A path into target/ with any other name, as a fixture's, names no binary.
 */
export const manifestNames = (manifest: string): string[] =>
  firsts(manifest, /^name\s*=\s*"([^"]+)"/gm);

/**
 * The file each workspace package specifier names, from each package's `exports` map, as
 * `@bazhen/protocol/id` → `packages/protocol/src/id.ts`. A subpath pattern stays one, its `*` in
 * both (`@bazhen/web-ui/*` → `packages/web-ui/src/*`), for falsify to match an import against;
 * a subpath the map withholds (`null`) names no file. `manifests` are the packages' folders and
 * their package.json text. A package.json that isn't JSON is why, by its folder.
 */
export function workspaceExports(manifests: [string, string][]): Record<string, string> | string {
  const files: Record<string, string> = {};
  for (const [dir, text] of manifests) {
    let parsed: unknown;
    try {
      parsed = JSON.parse(text);
    } catch (error) {
      return `${dir}/package.json isn't JSON: ${String(error)}`;
    }
    if (typeof parsed !== "object" || parsed === null) continue;
    const name: unknown = Reflect.get(parsed, "name");
    const exports: unknown = Reflect.get(parsed, "exports");
    const isMap = typeof exports === "object" && exports !== null && !Array.isArray(exports);
    if (typeof name !== "string" || !isMap) continue;
    for (const [subpath, file] of Object.entries(exports)) {
      if (typeof file === "string") files[`${name}${subpath.slice(1)}`] = posix.join(dir, file);
    }
  }
  return files;
}

/** A test file the branch changed: its path at HEAD, each side's text, and its base path. */
export type FileSides = {
  file: string;
  base: string | null;
  head: string | null;
  counterpart: string | null;
};

/**
 * A changed corpus case: its name, its `from`, why that doesn't show it moved, if it doesn't, and
 * the one path it renamed, if that is all that changed (`pathRenamed`).
 */
export type ChangedCase = {
  name: string;
  from: string | null;
  refusal: string | null;
  renamed: [string, string] | null;
};

/**
 * The corpus's cases that are new on the branch, read by the runner's own parser: a name the
 * base's corpus doesn't have, or a case that checks something else than the base's case of its
 * name (`caseContent`), whose files count only as far as they differ from its file's base. Each
 * with a `from` has why it isn't moved from that test (`movedRefusal`), or null. `base` and `head`
 * hold each side's case files by path; a copy that can't be read is the side and why, HEAD's
 * first.
 */
export function corpusCases(
  base: Readonly<Record<string, string>>,
  head: Readonly<Record<string, string>>,
  olds: Readonly<Record<string, FileSides>>,
): ChangedCase[] | { side: "base" | "head"; why: string } {
  const after = readCorpus(head);
  if (typeof after === "string") return { side: "head", why: after };
  const before = readCorpus(base);
  if (typeof before === "string") return { side: "base", why: before };
  const was = new Map(before.map((c) => [c.name, c]));
  return after.flatMap((c) => {
    const old = was.get(c.name);
    if (old !== undefined && caseContent(old) === caseContent(c)) return [];
    const renamed = old === undefined ? null : pathRenamed(old, c);
    const judged = renamed === null && c.from !== undefined;
    return [
      {
        name: c.name,
        from: c.from ?? null,
        refusal: judged ? (movedRefusal(c, olds) ?? null) : null,
        renamed,
      },
    ];
  });
}

/** A regex of `text` itself. */
const escaped = (text: string): string => text.replaceAll(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** What may stand next to a path's segment within one: a longer name or a path around it. */
const PATH_CHAR = String.raw`\p{L}\p{N}_.@-`;

/**
 * Before a path that starts where it stands: nothing of a longer name or path, though a relative
 * path's `./` or `../`, as many `../` as it climbs, may lead to it.
 */
const PATH_START = String.raw`(?<=(?:^|[^/${PATH_CHAR}])(?:\.\.?/(?:\.\./)*)?)`;

/** `path` where it stands as whole segments, not inside a longer name or path. */
const asSegments = (path: string): RegExp =>
  new RegExp(`${PATH_START}${escaped(path)}(?![${PATH_CHAR}])`, "u");

/** After a whole path: no longer name, though a `.` may end the sentence it stands in. */
const WHOLE_END = `(?:(?![${PATH_CHAR}])|(?=\\.(?![${PATH_CHAR}])))`;

/** `path` where text names it as a path: a folder above a `/`, or, if `whole`, the path itself. */
const inText = (path: string, whole: boolean): RegExp =>
  new RegExp(`${PATH_START}${escaped(path)}${whole ? WHOLE_END : "(?=/)"}`, "gu");

/**
 * Whether text names `from` as a path where it stands whole. A path of more than one segment
 * does, and so does a file of the case's with an extension. A single segment otherwise reads as
 * a word, so it names the path only above a `/`.
 */
const namedWhole = (from: string, counted: readonly string[]): boolean =>
  from.includes("/") || (from.includes(".") && counted.includes(from));

/** A rename of the paths `from` names, `from` itself and the paths below it, to `to`. */
type Rename = { from: string; to: string; text: RegExp };

/** `path` renamed if it is the rename's path or one below it. */
const movedPath = ({ from, to }: Rename, path: string): string =>
  path === from ? to : path.startsWith(`${from}/`) ? `${to}${path.slice(from.length)}` : path;

/** `text` with each place it names the rename's path as a path renamed. */
const movedText = ({ to, text: at }: Rename, text: string): string => text.replace(at, () => to);

/** An arg's `value` with its texts and its tables' keys renamed as text. */
function movedArg(rename: Rename, value: unknown): unknown {
  if (typeof value === "string") return movedText(rename, value);
  if (Array.isArray(value)) return value.map((item) => movedArg(rename, item));
  if (typeof value !== "object" || value === null || value instanceof Date) return value;
  return Object.fromEntries(
    Object.entries(value).map(([key, item]) => [movedText(rename, key), movedArg(rename, item)]),
  );
}

/**
 * Case `c` renamed: the paths of its tree and of its findings, and in its bodies, its findings'
 * texts and items and its args, each place that names the path as a path. Never its family, its
 * rules or the names of its args, which say what checks it, not what it checks.
 */
function renamedCase(c: CorpusCase, rename: Rename): CorpusCase {
  const tree = <T>(t: Readonly<Record<string, T>>, body: (value: T) => T): Record<string, T> =>
    Object.fromEntries(
      Object.entries(t).map(([path, value]) => [movedPath(rename, path), body(value)]),
    );
  const text = (value: string) => movedText(rename, value);
  return {
    ...c,
    args: Object.fromEntries(
      Object.entries(c.args).map(([name, value]) => [name, movedArg(rename, value)]),
    ),
    files: tree(c.files, text),
    own: tree(c.own, (body) => (body === null ? null : text(body))),
    findings: c.findings.map((f) => ({
      ...f,
      file: movedPath(rename, f.file),
      text: text(f.text),
      ...(f.item === undefined ? {} : { item: text(f.item) }),
    })),
  };
}

/** Every string in `value`, and every table's key. */
function textsIn(value: unknown): string[] {
  if (typeof value === "string") return [value];
  if (Array.isArray(value)) return value.flatMap(textsIn);
  if (typeof value !== "object" || value === null || value instanceof Date) return [];
  return Object.entries(value).flatMap(([key, item]) => [key, ...textsIn(item)]);
}

/** Every path a case has: its tree's, its base's included, and its findings'. */
const pathsOf = (c: CorpusCase): string[] =>
  [...new Set([...Object.keys(c.files), ...c.findings.map((f) => f.file)])].toSorted(byCodePoint);

/** What a case checks, its whole tree included: its base's files as much as its own. */
const checked = (c: CorpusCase): string =>
  JSON.stringify([
    caseContent(c),
    Object.entries(c.files).toSorted(([a], [b]) => byCodePoint(a, b)),
  ]);

/** `a` and `b` without the segments they end in alike, or undefined when either is left empty. */
function differing(a: string, b: string): [string, string] | undefined {
  const [x, y] = [a.split("/"), b.split("/")];
  while (x.length > 0 && y.length > 0 && x.at(-1) === y.at(-1)) {
    x.pop();
    y.pop();
  }
  return x.length === 0 || y.length === 0 ? undefined : [x.join("/"), y.join("/")];
}

/**
 * The one path `head`, a case of `base`'s name, renamed throughout, when that is all that changed,
 * or null. Each candidate pairs a path `base` has and `head` doesn't with one `head` has and `base`
 * doesn't, its base's tree included, less the segments they end in alike: `apps/web/index.html`
 * and `apps/poc/index.html` give `apps/web` to `apps/poc`. A move up a level leaves one side empty,
 * so it is never one. A candidate holds when `base` renamed (`renamedCase`) checks exactly what
 * `head` checks, its whole tree included, and `base` nowhere names the new path, so a rename never
 * merges two paths.
 */
export function pathRenamed(base: CorpusCase, head: CorpusCase): [string, string] | null {
  const [was, now] = [pathsOf(base), pathsOf(head)];
  const gone = was.filter((path) => !now.includes(path));
  const come = now.filter((path) => !was.includes(path));
  const goal = checked(head);
  const texts = textsIn([base.files, base.findings, base.args]);
  for (const a of gone) {
    for (const b of come) {
      const pair = differing(a, b);
      if (pair === undefined) continue;
      const [from, to] = pair;
      if (texts.some((text) => asSegments(to).test(text))) continue;
      const rename = { from, to, text: inText(from, namedWhole(from, was)) };
      if (checked(renamedCase(base, rename)) === goal) return pair;
    }
  }
  return null;
}

function readCorpus(corpus: Readonly<Record<string, string>>): CorpusCase[] | string {
  try {
    return parseCorpus(corpus);
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

/**
 * Whether `literal` holds exactly `text`: as one string, or as a template whose `${…}` all fall in
 * the last segment of `text`, a path, each standing for one character or more, once its fixed
 * text names a directory. So `` `crates/h/src/t${n}.rs` `` holds `crates/h/src/t0.rs`, while
 * `` `${dir}/a.rs` `` holds nothing.
 */
function holds(literal: Literal, text: string): boolean {
  const [fixed = "", ...rest] = literal;
  if (rest.length === 0) return fixed === text;
  if (!fixed.includes("/") || !text.startsWith(fixed) || text.slice(fixed.length).includes("/")) {
    return false;
  }
  const parts = [fixed, ...rest].map(escaped);
  return new RegExp(`^${parts.join("[^/]+")}$`, "su").test(text);
}

const holding = (literals: readonly Literal[], text: string): number =>
  literals.filter((literal) => holds(literal, text)).length;

/**
 * The texts of `texts` the test whose literals are `found` names as a string literal: in its own
 * call or a helper it reaches, or, unless `ownOnly`, in the file's code outside every other test
 * call, but never one borrowed from another test.
 */
function namedIn(found: TestLiterals, texts: readonly string[], ownOnly: boolean): string[] {
  return texts.filter((text) =>
    ownOnly
      ? holding(found.own, text) + holding(found.reached, text) > 0
      : holding(found.all, text) > holding(found.others, text),
  );
}

/** Keys in the order Rust's `toml` tables keep them: by their UTF-8 bytes. */
const byCodePoint = (a: string, b: string): number =>
  Buffer.compare(Buffer.from(a), Buffer.from(b));

/** Literals as falsify reads them: each lone surrogate U+FFFD. */
const wellFormed = (list: Literal[]): Literal[] =>
  list.map((l) => l.map((part) => part.toWellFormed()));

/**
 * Every string in `value`, an arg of a case: its strings, and the keys of its tables but, unless
 * `keys`, not its own (an args table's keys are the names of its args, not what the test passed).
 */
function stringsIn(value: unknown, keys: boolean): string[] {
  if (typeof value === "string") return [value];
  if (Array.isArray(value)) return value.flatMap((item) => stringsIn(item, true));
  if (typeof value !== "object" || value === null || value instanceof Date) return [];
  return Object.entries(value)
    .toSorted(([a], [b]) => byCodePoint(a, b))
    .flatMap(([key, item]) => [...(keys ? [key] : []), ...stringsIn(item, true)]);
}

/**
 * Why a new case's `from` doesn't show it moved out of the test it names, or undefined when it
 * does: that test is one in its file at the base and none in it at HEAD, in a test file the branch
 * changed (`olds`, by its exact path at the base). The case must also be tied to that test, so a
 * case can't claim a removed test it has nothing to do with. The test names, as a string literal
 * of its own call, of a helper it reaches or of its file's setup, one of the case's input paths;
 * a case with no findings, one in its own call or a helper it reaches. A string of the case's args
 * there ties it too, so a family that takes no files can move. Each finding's file must be named
 * the same way, or the test's own call must hold the finding's whole text, as for a finding in a
 * file the check names but the test never builds (`standards/signals.toml`). Several cases may
 * name one test, which made several calls; what proves each is the base's check passing it. The
 * tie is a heuristic: a helper many tests reach lets a case claim any of them, so a branch that
 * moves cases also shows each equals a recorded call of its test (docs/standards/testing.md).
 */
export function movedRefusal(
  { from, files, findings, args }: Pick<CorpusCase, "from" | "files" | "findings" | "args">,
  olds: Readonly<Record<string, FileSides>>,
): string | undefined {
  if (from === undefined) return "it has no from";
  const at = from.indexOf(" › ");
  const [file, title] = at === -1 ? ["", ""] : [from.slice(0, at), from.slice(at + 3)];
  if (file === "" || title === "") return `it isn't ${FROM_FORM}`;
  const old = Object.hasOwn(olds, file) ? olds[file] : undefined;
  if (old === undefined) return `${file} isn't the base path of a .test.ts file the branch changed`;
  const atHead = old.counterpart ?? old.file;
  for (const [text, copy, want] of [
    [old.base, `the base's copy of ${old.file}`, 1],
    [old.head, `HEAD's copy of ${atHead}`, 0],
  ] as const) {
    const tests = callsOf(text ?? "");
    if (typeof tests === "string") return `${copy} has ${tests}`;
    const count = tests.filter((t) => t.title === title).length;
    if (count !== want) {
      if (want === 0) return `HEAD still has a test "${title}" in ${atHead}`;
      return count === 0
        ? `the base has no test "${title}" in ${old.file}`
        : `the base has ${count} tests "${title}" in ${old.file}`;
    }
  }
  const read = testLiterals(old.base ?? "", title);
  if (typeof read === "string") return `the base's copy of ${old.file} has ${read}`;
  const found: TestLiterals = {
    own: wellFormed(read.own),
    reached: wellFormed(read.reached),
    others: wellFormed(read.others),
    all: wellFormed(read.all),
  };
  const inputs = Object.keys(files).toSorted(byCodePoint);
  const wanted = [...new Set([...inputs, ...findings.map((f) => f.file)])];
  const named = namedIn(found, wanted, findings.length === 0);
  const argTexts = [...new Set(stringsIn(args, false))].filter((s) => s !== "");
  const ownArgs = namedIn(found, argTexts, true);
  const own = "in its own call or a helper it reaches";
  if (!inputs.some((path) => named.includes(path)) && ownArgs.length === 0) {
    if (inputs.length === 0 && argTexts.length === 0) {
      return "it has no input to tie it to that test";
    }
    const none = [
      ...(inputs.length === 0
        ? []
        : [
            `none of its input paths (${inputs.join(", ")}) as a string literal` +
              (findings.length === 0 ? ` ${own}` : ""),
          ]),
      ...(argTexts.length === 0
        ? []
        : [`none of its args' strings (${argTexts.join(", ")}) ${own}`]),
    ];
    return `that test names ${none.join(", and ")}`;
  }
  const unnamed = findings
    .filter(
      (f) => !named.includes(f.file) && !found.own.some((l) => l.length === 1 && l[0] === f.text),
    )
    .map((f) => f.file);
  if (unnamed.length > 0) {
    return `that test doesn't name ${[...new Set(unnamed)].join(", ")}, where its findings are, as a string literal, nor hold their text in its own call`;
  }
  return undefined;
}

/** What a JSON file a command was to write holds: JSON, or why it isn't there to read. */
export type Written = "json" | "missing" | "notJson" | { unreadable: string };

const isText = (value: unknown): value is string => typeof value === "string";
const keyOf = (value: unknown, key: string): unknown =>
  typeof value === "object" && value !== null
    ? Object.entries(value).find(([k]) => k === key)?.[1]
    : undefined;

/** The text of the file at `path` as UTF-8, a byte-order mark kept; an error for any other. */
function utf8At(path: string): string | { code: unknown } {
  let bytes: Buffer;
  try {
    bytes = readFileSync(path);
  } catch (error) {
    return { code: keyOf(error, "code") ?? String(error) };
  }
  try {
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return { code: undefined };
  }
}

/** What the JSON file at `path` holds, with the value when it is JSON. A file that isn't UTF-8
 * isn't JSON: vitest writes UTF-8. */
function readWritten(path: string): { written: Written; value?: unknown } {
  const text = utf8At(path);
  if (!isText(text)) {
    if (text.code === "ENOENT") return { written: "missing" };
    return isText(text.code) ? { written: { unreadable: text.code } } : { written: "notJson" };
  }
  try {
    return { written: "json", value: JSON.parse(text) as unknown };
  } catch {
    return { written: "notJson" };
  }
}

/** `value` as a vitest JSON report: `testResults`, each with a `name` and `assertionResults` of a
 * title, a status and failure messages. Undefined for anything else. */
function wholeReport(value: unknown): VitestReport | undefined {
  const suites = keyOf(value, "testResults");
  if (!Array.isArray(suites)) return undefined;
  const read: VitestReport["testResults"] = [];
  for (const suite of suites) {
    const [name, tests, message] = ["name", "assertionResults", "message"].map((k) =>
      keyOf(suite, k),
    );
    if (!isText(name) || !Array.isArray(tests)) return undefined;
    const results = [];
    for (const t of tests) {
      const [title, status, failureMessages] = ["title", "status", "failureMessages"].map((k) =>
        keyOf(t, k),
      );
      if (!isText(title) || !isText(status)) return undefined;
      if (!Array.isArray(failureMessages) || !failureMessages.every(isText)) return undefined;
      const line = lineOf(keyOf(t, "location"));
      results.push({ title, status, failureMessages, location: line === null ? null : { line } });
    }
    read.push(
      isText(message)
        ? { name, message, assertionResults: results }
        : { name, assertionResults: results },
    );
  }
  return { testResults: read };
}

/**
 * The file a stack's line is at: `at name (path:line:col)`, `at path:line:col`, either maybe
 * `async`, the path maybe a file URL, kept as written. Undefined for a line that isn't a frame or
 * has no place, as `at async Promise.all (index 0)`.
 */
export function framePath(line: string): string | undefined {
  const at = line.trimStart();
  if (!at.startsWith("at ")) return undefined;
  const frame = at.slice("at ".length).trimEnd();
  if (frame === "" || /[\r\u2028\u2029]/u.test(frame)) return undefined;
  const open = frame.endsWith(")") ? frame.lastIndexOf("(") : -1;
  const inside = open === -1 ? undefined : frame.slice(open + 1, -1);
  const place =
    inside !== undefined && !inside.includes(")")
      ? inside
      : frame.startsWith("async ")
        ? frame.slice("async ".length)
        : frame;
  const found = /^(.+):(\d+):(\d+)$/su.exec(place);
  return found?.[1];
}

/** A failure message from an `AssertionError`, as an `expect` throws. */
const ASSERTION = /^AssertionError(?![A-Za-z0-9_])/u;

/** The file of a stack's first frame outside node and `node_modules`, which an `expect` in the
 * test's body puts in the test file, and a helper's throw elsewhere; null for none. */
function ownFrame(message: string): string | null {
  const own = message
    .split("\n")
    .map(framePath)
    .find((p) => p !== undefined && !p.startsWith("node:") && !p.includes("/node_modules/"));
  return own ?? null;
}

/** One test's result as falsify judges it. */
export type ReadTest = {
  title: string;
  status: string;
  outcome: Outcome;
  /** The first line of its first failure message. */
  failureLine: string | null;
  /** For each failure message from an `AssertionError`, the file its stack is first in. */
  assertionFrames: (string | null)[];
  /** The line vitest places the call that made it at, or null for none. */
  line: number | null;
};

/** One test file's results, and the first line of why it failed to load. */
export type ReadSuite = { name: string; messageLine: string | null; tests: ReadTest[] };

/** A result's line, when its location names one. */
const lineOf = (location: unknown): number | null =>
  lineOrNull(
    typeof location === "object" && location !== null && "line" in location
      ? location.line
      : undefined,
  );

const readSuites = (report: VitestReport): ReadSuite[] =>
  report.testResults.map((suite) => ({
    name: suite.name,
    messageLine: suite.message === undefined ? null : (firstLine(suite.message) ?? null),
    tests: suite.assertionResults.map((t) => ({
      title: t.title,
      status: t.status,
      outcome: outcomeOf(t),
      failureLine: firstLine(t.failureMessages[0]) ?? null,
      assertionFrames: t.failureMessages.filter((m) => ASSERTION.test(m.trimStart())).map(ownFrame),
      line: lineOf(t.location),
    })),
  }));

/**
 * What one vitest run left: its JSON report at `reportPath`, whole when it is one; else what
 * falsify's reporter recorded at `recordsPath` (nothing, when that can't be read).
 */
export function readReport(
  reportPath: string,
  recordsPath: string,
): { written: Written; whole: ReadSuite[] | null; recorded: ReadSuite[] } {
  const { written, value } = readWritten(reportPath);
  const whole = written === "json" ? wholeReport(value) : undefined;
  if (whole !== undefined) return { written, whole: readSuites(whole), recorded: [] };
  const records = utf8At(recordsPath);
  return {
    written,
    whole: null,
    recorded: readSuites(partialReport(isText(records) ? records : "")),
  };
}

/**
 * The test files a `vitest list --filesOnly --json=<file>` listing at `path` names, by the project
 * each runs in, in the order the listing first names each project, relative to whichever of
 * `roots` holds them. Null for anything that isn't such a listing, or names a file outside them.
 */
export function readListing(
  path: string,
  roots: string[],
): { written: Written; projects: [string, string[]][] | null } {
  const { written, value } = readWritten(path);
  if (written !== "json" || !Array.isArray(value)) return { written, projects: null };
  const projects = new Map<string, string[]>();
  for (const listed of value) {
    const [file, project] = ["file", "projectName"].map((k) => keyOf(listed, k));
    if (!isText(file) || !isText(project)) return { written, projects: null };
    const root = roots.find((r) => file.startsWith(`${r}/`));
    if (root === undefined) return { written, projects: null };
    const files = projects.get(project) ?? [];
    files.push(file.slice(root.length + 1));
    projects.set(project, files);
  }
  return { written, projects: [...projects] };
}
