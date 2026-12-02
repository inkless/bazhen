// Runs the standards corpus (standards/corpus/<family>.toml, read by standards-corpus-cases.ts)
// through the TS check. FAMILIES maps each family to the exported function of check-standards.ts
// or signal-paths.ts that it runs, and how a case's tree and args become that function's
// arguments; findingsOf keys what the function returns through the family's rules. Anything a
// case asks for that this can't give, and any message no rule of the family finds, fails: a case
// is never run as one with fewer findings.

import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "smol-toml";
import * as check from "./check-standards.ts";
import * as signals from "./signal-paths.ts";
import {
  type CorpusCase,
  type CorpusRule,
  type Finding,
  parseCorpus,
  parseRules,
} from "./standards-corpus-cases.ts";

/**
 * One of a family's parameters, in order: `paths` the tree's paths, sorted; `read` a reader of
 * the tree that throws on a path it doesn't hold; `file` and `text` the path and text of a tree
 * of one file; `entries` the tree as `{ path, text }`s; `arg` the case's arg of that name, as
 * TOML gives it, a `set` of a TOML array, or the `json` a TOML string holds (for values with
 * nulls, such as cargo metadata). An optional arg the case leaves out is passed as undefined, so
 * the function's own default holds.
 */
export type Param =
  | { kind: "paths" | "read" | "file" | "text" | "entries" }
  | { kind: "arg"; name: string; as: "value" | "set" | "json"; shape: Shape; optional: boolean };

/** What TOML value an arg must be: a value arg's own shape, a set's array, a json's string. */
export type Shape = "string" | "number" | "boolean" | "array" | "table";

/** A family: the check's function it runs, its parameters, and the lists it reads live. */
export interface Family {
  readonly run: (...args: never[]) => unknown;
  readonly params: readonly Param[];
  /**
   * The lists (`<file>:<NAME>`) the function reads for case `c` beyond its arguments, which the
   * case must name in its `uses`, so a change to one that breaks the case says why.
   */
  readonly lists?: (c: CorpusCase) => readonly string[];
}

const PATHS: Param = { kind: "paths" };
const READ: Param = { kind: "read" };
const FILE: Param = { kind: "file" };
const TEXT: Param = { kind: "text" };
const ENTRIES: Param = { kind: "entries" };
const value = (name: string, shape: Shape, optional = false): Param => ({
  kind: "arg",
  name,
  as: "value",
  shape,
  optional,
});
const set = (name: string, optional = false): Param => ({
  kind: "arg",
  name,
  as: "set",
  shape: "array",
  optional,
});
const json = (name: string, optional = false): Param => ({
  kind: "arg",
  name,
  as: "json",
  shape: "string",
  optional,
});

const ALLOWED_SIGNALS = "standards/signals.toml:ALLOWED_SIGNALS";
const SIGNAL_CHOKEPOINTS = "standards/signals.toml:SIGNAL_CHOKEPOINTS";
const PRODUCT_CHOKEPOINTS = "standards/signals.toml:PRODUCT_CHOKEPOINTS";
const HEAVY_CRATES = "standards/crates.toml:HEAVY_CRATES";
const CFG_ALLOWED = "standards/crates.toml:CFG_ALLOWED";
const CFG_VALUES = "standards/crates.toml:CFG_VALUES";
const COUNTED_KILLS_TARGETS = "standards/tests.toml:COUNTED_KILLS_TARGETS";

/** Every family a case file may name, by its file's name. */
export const FAMILIES: Readonly<Record<string, Family>> = {
  "allowed-signal-files": {
    run: check.allowedSignalFileFailures,
    params: [value("files", "array")],
    lists: () => [ALLOWED_SIGNALS],
  },
  "allowed-signals": {
    run: signals.allowedSignalFailures,
    params: [FILE, TEXT],
    lists: () => [ALLOWED_SIGNALS],
  },
  attributes: {
    run: check.attributeFailures,
    params: [FILE, TEXT, value("unsafeModules", "table")],
    lists: () => [CFG_ALLOWED, CFG_VALUES],
  },
  "base-list": {
    run: check.baseListFailures,
    params: [value("before", "array"), value("files", "number")],
  },
  "capped-scripts": {
    run: check.cappedScriptFailures,
    params: [
      value("file", "string"),
      value("scripts", "table"),
      value("noun", "string", true),
      set("countsKills", true),
    ],
  },
  "cargo-manifests": { run: check.cargoManifestFailures, params: [PATHS, READ] },
  compiled: { run: check.compiledFailures, params: [PATHS, READ] },
  "crate-macros": { run: check.crateMacroFailures, params: [ENTRIES] },
  "crate-manifest": { run: check.crateManifestFailures, params: [TEXT] },
  decoders: {
    run: check.decoderFailures,
    params: [
      PATHS,
      READ,
      value("fuzzed", "table"),
      value("notDecoders", "table"),
      value("publicByteFields", "table", true),
      value("foreignMacros", "table", true),
    ],
  },
  "frozen-fixtures": {
    run: check.frozenFixtureFailures,
    params: [value("changed", "array"), value("shipped", "array")],
  },
  "frozen-holder-versions": { run: check.frozenHolderVersionFailures, params: [TEXT] },
  "fuzz-manifest": { run: check.fuzzManifestFailures, params: [FILE, TEXT] },
  harness: { run: check.harnessFailures, params: [FILE, TEXT] },
  "harness-names": {
    run: check.harnessNameFailures,
    params: [
      PATHS,
      READ,
      value("crates", "table"),
      value("vocabulary", "table"),
      value("named", "table"),
    ],
  },
  "heavy-dependencies": {
    run: check.heavyDependencyFailures,
    params: [
      json("metadata"),
      value("lock", "string"),
      value("allowed", "table"),
      value("heavy", "array", true),
    ],
    lists: (c) => (c.args.heavy === undefined ? [HEAVY_CRATES] : []),
  },
  macros: { run: check.macroFailures, params: [FILE, TEXT, value("macroModules", "table")] },
  "make-names": { run: check.makeNameFailures, params: [FILE, TEXT, set("targets")] },
  makefile: {
    run: check.makefileFailures,
    params: [PATHS, READ],
    lists: () => [COUNTED_KILLS_TARGETS],
  },
  "member-dependencies": { run: check.memberDependencyFailures, params: [FILE, TEXT] },
  metadata: { run: check.metadataFailures, params: [json("metadata"), PATHS] },
  "migration-history": {
    run: check.migrationHistoryFailures,
    params: [value("changed", "array"), value("before", "array"), value("now", "array")],
  },
  "migration-impl": {
    run: check.migrationImplFailures,
    params: [value("text", "string"), ENTRIES],
  },
  "migration-list": {
    run: check.migrationListFailures,
    params: [value("names", "array"), value("files", "array")],
  },
  "migration-sources": { run: check.migrationSourceFailures, params: [value("listed", "array")] },
  "migrations-file": { run: check.migrationsFileFailures, params: [TEXT] },
  numbered: {
    run: check.numberedFailures,
    params: [value("names", "array"), value("numbered", "array")],
  },
  "numbered-history": {
    run: check.numberedHistoryFailures,
    params: [value("before", "array"), value("now", "array"), value("baseHasFiles", "boolean")],
  },
  partitions: { run: check.partitionFailures, params: [FILE, TEXT] },
  "product-chokepoints": {
    run: check.productChokepointFailures,
    params: [value("chokepoints", "array"), set("product")],
  },
  "root-manifest": { run: check.rootManifestFailures, params: [TEXT] },
  rust: {
    run: check.rustFailures,
    params: [PATHS, READ, value("unsafeModules", "table"), json("options", true)],
  },
  "rust-list-shape": { run: check.rustListShapeFailures, params: [TEXT] },
  "shipped-code": { run: check.shippedCodeFailures, params: [value("baseText", "string"), TEXT] },
  "shipped-entries": {
    run: check.shippedEntryFailures,
    params: [value("before", "array"), value("now", "array")],
  },
  "signal-chokepoints": {
    run: check.signalChokepointFailures,
    params: [PATHS, READ],
    lists: () => [SIGNAL_CHOKEPOINTS, ALLOWED_SIGNALS, PRODUCT_CHOKEPOINTS],
  },
  skills: { run: check.skillFailures, params: [FILE, value("dir", "string"), TEXT] },
  suppressions: { run: check.suppressionFailures, params: [FILE, TEXT] },
  "test-signal-dependencies": { run: check.testSignalDependencyFailures, params: [FILE, TEXT] },
  "unmarked-signalling-tests": {
    run: check.unmarkedSignallingTests,
    params: [PATHS, READ, value("nonSignallingCloses", "table", true), set("holderCrates", true)],
  },
  "unsafe-modules": { run: check.unsafeModuleFailures, params: [FILE, TEXT] },
};

/** The kinds of parameter that hand the function the case's files. */
const TREE_KINDS: ReadonlySet<Param["kind"]> = new Set([
  "paths",
  "read",
  "file",
  "text",
  "entries",
]);

/** The arguments `family` takes for case `c`; throws on what the case can't give. */
export function argumentsOf(c: CorpusCase, family: Family): unknown[] {
  const paths = Object.keys(c.files).toSorted();
  const declared = new Set(family.params.flatMap((p) => (p.kind === "arg" ? [p.name] : [])));
  const stray = Object.keys(c.args).find((name) => !declared.has(name));
  if (stray !== undefined) throw new Error(`the ${c.family} family takes no arg ${stray}`);
  if (paths.length > 0 && !family.params.some((p) => TREE_KINDS.has(p.kind))) {
    throw new Error(`the ${c.family} family reads no files, and the case has ${paths.length}`);
  }
  const single = () => {
    const [only, ...more] = paths;
    if (only === undefined || more.length > 0) {
      throw new Error(`the ${c.family} family reads one file, and the case has ${paths.length}`);
    }
    return only;
  };
  return family.params.map((p) => {
    switch (p.kind) {
      case "paths":
        return paths;
      case "read":
        return (path: string) => {
          const text = Object.hasOwn(c.files, path) ? c.files[path] : undefined;
          if (text === undefined) throw new Error(`the check read ${path}, which the case lacks`);
          return text;
        };
      case "file":
        return single();
      case "text":
        return c.files[single()];
      case "entries":
        return paths.map((path) => ({ path, text: c.files[path] }));
      case "arg":
        return argOf(c, p);
      default:
        throw new Error("a parameter of no kind");
    }
  });
}

/** The shape of `given`, a TOML value; a date, which no family takes, is its own. */
function shapeOf(given: unknown): Shape | "date" {
  if (Array.isArray(given)) return "array";
  if (given instanceof Date) return "date";
  if (typeof given === "string") return "string";
  if (typeof given === "number") return "number";
  if (typeof given === "boolean") return "boolean";
  return "table";
}

/** Case `c`'s arg for the parameter `p`, as `p` takes it. */
function argOf(c: CorpusCase, p: Extract<Param, { kind: "arg" }>): unknown {
  const given = c.args[p.name];
  if (given === undefined) {
    if (p.optional) return undefined;
    throw new Error(`the ${c.family} family needs the arg ${p.name}`);
  }
  const shape = shapeOf(given);
  if (shape !== p.shape) {
    throw new Error(
      `the ${c.family} family takes TOML ${p.shape} for the arg ${p.name}, and the case's is ${shape}`,
    );
  }
  if (p.as === "set" && Array.isArray(given)) return new Set(given);
  if (p.as === "json" && typeof given === "string") {
    const parsed: unknown = JSON.parse(given);
    return parsed;
  }
  return given;
}

/** A finding's file and its line or item, when its rule's pattern doesn't name them itself. */
const KEY = /^(?<file>[^\s:]+?)(?:::(?<item>[^\s:][^\s]*?)|:(?<line>\d+))?:(?: |$)/u;

/**
 * `text`, one message of the TS check, keyed: the one rule of `rules` whose pattern finds it, and
 * the file and line or item from the pattern's named groups or, without them, from the
 * message's head (`path:line: `, `path::item: ` or `path: `). Throws when no rule or two find
 * it, or when it has no head to key it by.
 */
export function keyOf(text: string, rules: readonly CorpusRule[]): Finding {
  const found = rules.flatMap((rule) => {
    const match = rule.pattern.exec(text);
    return match === null ? [] : [{ rule, groups: match.groups ?? {} }];
  });
  const [one, ...more] = found;
  if (one === undefined) throw new Error(`no rule of the family finds "${text}"`);
  if (more.length > 0) {
    throw new Error(
      `rules ${found.map((f) => f.rule.id).join(", ")} all find "${text}": each needs one`,
    );
  }
  // The key comes whole from one place: the rule's groups when they name the file, else the head.
  const { file, line, item } =
    one.groups.file === undefined ? (KEY.exec(text)?.groups ?? {}) : one.groups;
  if (file === undefined) throw new Error(`"${text}" names no file for its key`);
  return {
    rule: one.rule.id,
    file,
    ...(line === undefined ? {} : { line: Number(line) }),
    ...(item === undefined ? {} : { item }),
    text,
  };
}

/**
 * What the TS check finds for case `c`, keyed through its family's rules, in the check's order.
 * Throws on a family FAMILIES lacks, on what the case can't give its function, and on a result
 * that isn't a list of messages.
 */
export function findingsOf(
  c: CorpusCase,
  rules: readonly CorpusRule[],
  families: Readonly<Record<string, Family>> = FAMILIES,
): Finding[] {
  const family = Object.hasOwn(families, c.family) ? families[c.family] : undefined;
  if (family === undefined) throw new Error(`no family ${c.family} in FAMILIES`);
  const unnamed = (family.lists?.(c) ?? []).filter((list) => !c.uses.includes(list));
  if (unnamed.length > 0) {
    throw new Error(
      `the ${c.family} family reads ${unnamed.join(", ")} live, so the case must name it in uses`,
    );
  }
  const out: unknown = Reflect.apply(family.run, undefined, argumentsOf(c, family));
  if (!Array.isArray(out) || !out.every((m) => typeof m === "string")) {
    throw new Error(`the ${c.family} family's function returned no list of messages`);
  }
  const own = rules.filter((r) => r.family === c.family);
  return out.map((text) => keyOf(text, own));
}

const ROOT = fileURLToPath(new URL("..", import.meta.url));

/**
 * Why the lists case `c` says it reads (`uses`, each `<file>:<NAME>` from the repository's root)
 * can't be what it reads: a file that isn't there, or that doesn't hold the name.
 */
export function staleUses(
  c: CorpusCase,
  read = (path: string) => readFileSync(join(ROOT, path), "utf8"),
): string[] {
  return c.uses.flatMap((use) => {
    const at = /^(?<file>[^:\s]+):(?<name>[A-Za-z_][\w]*)$/u.exec(use)?.groups;
    if (at?.file === undefined || at.name === undefined) return [`${use} isn't <file>:<NAME>`];
    let text: string;
    try {
      text = read(at.file);
    } catch {
      return [`${use}: there is no ${at.file}`];
    }
    const holds = listsIn(at.file, text);
    if (typeof holds === "string") return [`${use}: ${holds}`];
    return holds.includes(at.name) ? [] : [`${use}: ${at.file} has no ${at.name}`];
  });
}

/**
 * The lists `file` defines: a TOML file's top-level keys, a TS file's top-level consts. A name
 * in a comment, or deeper in the file, defines none. Why not, for a file of another kind, or a
 * TOML file that doesn't parse.
 */
function listsIn(file: string, text: string): string[] | string {
  if (file.endsWith(".toml")) {
    try {
      return Object.keys(parse(text));
    } catch (error) {
      return `${file} isn't TOML: ${String(error)}`;
    }
  }
  if (/\.[cm]?ts$/u.test(file)) {
    return [...text.matchAll(/^(?:export )?const (\w+)\b/gmu)].flatMap((m) => m[1] ?? []);
  }
  return `${file} is neither a .toml nor a .ts file`;
}
const CORPUS = fileURLToPath(new URL("../standards/corpus/", import.meta.url));

/** An entry under the corpus folder, as readdirSync with file types gives it. */
export interface CorpusEntry {
  readonly name: string;
  readonly parentPath: string;
  isFile(): boolean;
  isDirectory(): boolean;
}

/**
 * The files of `entries`, every entry under the corpus folder. Throws on one that is neither a
 * file nor a folder, such as a link, which a reader would follow out of the corpus or skip.
 */
export function corpusFiles(entries: readonly CorpusEntry[]): string[] {
  const odd = entries.find((entry) => !entry.isFile() && !entry.isDirectory());
  if (odd !== undefined) {
    throw new Error(`${join(odd.parentPath, odd.name)} is neither a file nor a folder`);
  }
  return entries.filter((entry) => entry.isFile()).map((e) => join(e.parentPath, e.name));
}

/** Every file under standards/corpus/, by its path from the repository's root. */
export function corpusOnDisk(dir = CORPUS): Record<string, string> {
  return Object.fromEntries(
    corpusFiles(readdirSync(dir, { recursive: true, withFileTypes: true })).map((path) => [
      relative(ROOT, path).split("\\").join("/"),
      readFileSync(path, "utf8"),
    ]),
  );
}

/** The corpus on disk: its cases and its rules. */
export function loadCorpus(corpus = corpusOnDisk()): { cases: CorpusCase[]; rules: CorpusRule[] } {
  return { cases: parseCorpus(corpus), rules: parseRules(corpus) };
}
