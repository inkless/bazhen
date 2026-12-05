// What falsify reads of TypeScript beyond each file's test calls, read here so the Rust falsify
// never re-implements JavaScript: `scripts/falsify-serve.ts` answers it with these.
import { posix } from "node:path";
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
 * `@bazhen/protocol/id` → `packages/protocol/src/id.ts`. `manifests` are the packages' folders
 * and their package.json text. A package.json that isn't JSON is why, by its folder.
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
