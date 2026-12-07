// The standards check's cases as data: standards/corpus/<family>.toml, each case an input tree and
// the findings the check gives for it, so that every tool that implements the check runs the same
// cases. This parses and resolves text alone; what runs a case lives with the check that runs it.
// A case file that can't be read whole is refused, never read as one with fewer cases.
//
// Each case file declares its family's rules in a [rules] table: a stable id, "<family>.<what>",
// for what the rule forbids, and a pattern over the TS check's message. The pattern is the TS
// check's adapter only: the TS runner derives each finding's rule from the message through it,
// while the Rust check emits the ids itself. Every finding names a rule its file declares.

import { parse } from "smol-toml";

/** A file of cases: its family is its name. */
export const CORPUS_FILE = /^standards\/corpus\/([^/]+)\.toml$/;

/** What `from` looks like: the test a case came from, as falsify names one. */
export const FROM_FORM = "<test file> › <test title>";

/** One finding the check gives for a case: its key (rule, file, line or item) and its text. */
export interface Finding {
  readonly rule: string;
  readonly file: string;
  readonly line?: number;
  readonly item?: string;
  readonly text: string;
}

/** One rule of a family: its id and the pattern that finds it in the TS check's message. */
export interface CorpusRule {
  readonly family: string;
  readonly id: string;
  readonly pattern: RegExp;
}

/** A case with its base, drops and edits applied: what a check runs. */
export interface CorpusCase {
  readonly family: string;
  /** Unique over the corpus: the title the case runs under. */
  readonly name: string;
  /** The test the case was moved out of, as `<test file> › <test title>`. */
  readonly from?: string;
  /** The lists the check reads beside the case's input, e.g. `signals.toml:ALLOWED_SIGNALS`. */
  readonly uses: readonly string[];
  readonly args: Readonly<Record<string, unknown>>;
  readonly files: Readonly<Record<string, string>>;
  /** The files that differ from its file's base, by path: each one's body, or null if dropped. */
  readonly own: Readonly<Record<string, string | null>>;
  readonly findings: readonly Finding[];
  /** The pattern of each rule its findings name, by id: a changed pattern changes the case. */
  readonly patterns: Readonly<Record<string, string>>;
}

const FILE_KEYS = ["rules", "base", "case"];
const BASE_KEYS = ["files"];
const CASE_KEYS = ["name", "from", "uses", "args", "files", "drop", "edit", "finding"];
const EDIT_KEYS = ["file", "old", "new"];
const FINDING_KEYS = ["rule", "file", "line", "item", "text"];

type Table = Record<string, unknown>;

const isTable = (value: unknown): value is Table =>
  typeof value === "object" && value !== null && !Array.isArray(value) && !(value instanceof Date);

function only(table: Table, keys: readonly string[], where: string): void {
  const stray = Object.keys(table).find((key) => !keys.includes(key));
  if (stray !== undefined) throw new Error(`${where}: holds ${stray}, which a case file doesn't`);
}

function text(value: unknown, where: string): string {
  if (typeof value !== "string") throw new Error(`${where} isn't a string`);
  return value;
}

/** `value` as a path relative to the case's tree: no leading or trailing `/`, `.`, `..` or `//`. */
function relPath(value: unknown, where: string): string {
  const path = text(value, where);
  if (path.split("/").some((part) => part === "" || part === "." || part === "..")) {
    throw new Error(`${where} isn't a relative path with no . or .. parts: "${path}"`);
  }
  return path;
}

function texts(value: unknown, where: string): string[] {
  if (value === undefined) return [];
  if (!Array.isArray(value)) throw new Error(`${where} isn't a list of strings`);
  return value.map((item, i) => text(item, `${where}[${i}]`));
}

function tree(value: unknown, where: string): Record<string, string> {
  if (value === undefined) return {};
  if (!isTable(value)) throw new Error(`${where} isn't a table of paths`);
  return Object.fromEntries(
    Object.entries(value).map(([path, body]) => [
      relPath(path, `${where} key`),
      text(body, `${where}."${path}"`),
    ]),
  );
}

function tables(value: unknown, where: string): Table[] {
  if (value === undefined) return [];
  if (!Array.isArray(value) || !value.every(isTable)) {
    throw new Error(`${where} isn't an array of tables`);
  }
  return value;
}

function finding(table: Table, where: string): Finding {
  only(table, FINDING_KEYS, where);
  const { line, item } = table;
  if (line !== undefined && !(typeof line === "number" && Number.isInteger(line) && line > 0)) {
    throw new Error(`${where}.line isn't a line number`);
  }
  return {
    rule: text(table.rule, `${where}.rule`),
    file: relPath(table.file, `${where}.file`),
    ...(line === undefined ? {} : { line }),
    ...(item === undefined ? {} : { item: text(item, `${where}.item`) }),
    text: text(table.text, `${where}.text`),
  };
}

/** The case `table` of `family` over `base`, resolved: its files, drops, then edits, in order. */
function resolved(
  family: string,
  base: Readonly<Record<string, string>>,
  table: Table,
  where: string,
): Omit<CorpusCase, "patterns"> {
  only(table, CASE_KEYS, where);
  const name = text(table.name, `${where}.name`);
  if (name.trim() === "") throw new Error(`${where}.name is empty`);
  const at = `${where} ("${name}")`;
  const from = table.from === undefined ? undefined : text(table.from, `${at}.from`);
  if (from !== undefined && !/^\S.* › \S/.test(from)) {
    throw new Error(`${at}.from isn't ${FROM_FORM}`);
  }
  if (table.args !== undefined && !isTable(table.args)) throw new Error(`${at}.args isn't a table`);
  const files = { ...base, ...tree(table.files, `${at}.files`) };
  for (const [i, path] of texts(table.drop, `${at}.drop`).entries()) {
    relPath(path, `${at}.drop[${i}]`);
    if (!(path in files)) throw new Error(`${at}.drop names ${path}, which it doesn't have`);
    delete files[path];
  }
  for (const [i, edit] of tables(table.edit, `${at}.edit`).entries()) {
    const here = `${at}.edit[${i}]`;
    only(edit, EDIT_KEYS, here);
    const file = relPath(edit.file, `${here}.file`);
    const old = text(edit.old, `${here}.old`);
    const now = text(edit.new, `${here}.new`);
    const body = files[file];
    if (body === undefined) throw new Error(`${here} edits ${file}, which it doesn't have`);
    const times = old === "" ? 0 : body.split(old).length - 1;
    if (times !== 1) {
      throw new Error(`${here}: its old text is in ${file} ${times} times, not once`);
    }
    files[file] = body.replace(old, () => now);
  }
  const own: Record<string, string | null> = {};
  for (const path of new Set([...Object.keys(base), ...Object.keys(files)])) {
    if (files[path] !== base[path]) own[path] = files[path] ?? null;
  }
  return {
    family,
    name,
    ...(from === undefined ? {} : { from }),
    uses: texts(table.uses, `${at}.uses`),
    args: table.args ?? {},
    files,
    own,
    findings: tables(table.finding, `${at}.finding`).map((f, i) =>
      finding(f, `${at}.finding[${i}]`),
    ),
  };
}

/** The rules a case file declares, each id its family's and each pattern a regex. */
function rulesOf(family: string, value: unknown, path: string): CorpusRule[] {
  if (value === undefined) return [];
  if (!isTable(value)) throw new Error(`${path}: rules isn't a table of ids`);
  return Object.entries(value).map(([id, pattern]) => {
    const where = `${path}: rules."${id}"`;
    if (!id.startsWith(`${family}.`) || id.length === family.length + 1) {
      throw new Error(`${where} isn't an id of the ${family} family (${family}.<what>)`);
    }
    const source = text(pattern, where);
    if (source === "") throw new Error(`${where} is an empty pattern, which finds every message`);
    try {
      return { family, id, pattern: new RegExp(source, "u") };
    } catch (error) {
      throw new Error(`${where} isn't a pattern: ${String(error)}`, { cause: error });
    }
  });
}

/**
 * Every case of the corpus whose files `corpus` holds, by path, each resolved. Throws, naming the
 * file and case, on anything that isn't a case file, on a name two cases share, and on a finding
 * whose rule its file doesn't declare.
 */
export function parseCorpus(corpus: Readonly<Record<string, string>>): CorpusCase[] {
  return readCorpus(corpus).cases;
}

/** Every rule the corpus's case files declare, by file, as `parseCorpus` reads them. */
export function parseRules(corpus: Readonly<Record<string, string>>): CorpusRule[] {
  return readCorpus(corpus).rules;
}

function readCorpus(corpus: Readonly<Record<string, string>>): {
  cases: CorpusCase[];
  rules: CorpusRule[];
} {
  const cases: CorpusCase[] = [];
  const rules: CorpusRule[] = [];
  const seen = new Map<string, string>();
  for (const [path, source] of Object.entries(corpus).toSorted(([a], [b]) => (a < b ? -1 : 1))) {
    const family = CORPUS_FILE.exec(path)?.[1];
    if (family === undefined) throw new Error(`${path} isn't a case file (${CORPUS_FILE.source})`);
    let doc: Table;
    try {
      doc = parse(source);
    } catch (error) {
      throw new Error(`${path}: ${error instanceof Error ? error.message : String(error)}`, {
        cause: error,
      });
    }
    only(doc, FILE_KEYS, path);
    const declared = rulesOf(family, doc.rules, path);
    rules.push(...declared);
    const ids = new Map(declared.map((r) => [r.id, r.pattern.source]));
    const shared = doc.base ?? {};
    if (!isTable(shared)) throw new Error(`${path}: base isn't a table`);
    only(shared, BASE_KEYS, `${path}: base`);
    const base = tree(shared.files, `${path}: base.files`);
    for (const [i, table] of tables(doc.case, `${path}: case`).entries()) {
      const read = resolved(family, base, table, `${path}: case[${i}]`);
      const undeclared = read.findings.find((f) => !ids.has(f.rule));
      if (undeclared !== undefined) {
        throw new Error(
          `${path}: case "${read.name}" has a finding of rule ${undeclared.rule}, which its rules don't declare`,
        );
      }
      const one: CorpusCase = {
        ...read,
        patterns: Object.fromEntries(read.findings.map((f) => [f.rule, ids.get(f.rule) ?? ""])),
      };
      const twin = seen.get(one.name);
      if (twin !== undefined) {
        throw new Error(`${path}: case "${one.name}" has the name of a case in ${twin}`);
      }
      seen.set(one.name, path);
      cases.push(one);
    }
  }
  return { cases, rules };
}

/**
 * What a case checks, as text that two copies of the case share only when it is the same: its
 * name and `from` don't count, and nor do the live lists it names (`uses`), which the runner
 * checks against its family's but never feeds to the check; its rules' patterns do. Of its files,
 * only those it changes from its file's base count, and those its findings name, so a change to
 * the base that every case of the file shares changes only the cases that edit what changed or
 * expect a finding in it.
 */
export function caseContent({ family, args, files, own, findings, patterns }: CorpusCase): string {
  const sorted = (value: unknown): unknown =>
    Array.isArray(value)
      ? value.map(sorted)
      : isTable(value)
        ? Object.fromEntries(
            Object.keys(value)
              .toSorted()
              .map((key) => [key, sorted(value[key])]),
          )
        : value;
  const named = Object.fromEntries(findings.map((f) => [f.file, files[f.file] ?? null]));
  return JSON.stringify(sorted({ family, args, own, named, findings, patterns }));
}
