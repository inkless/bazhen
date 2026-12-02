// The standards gate's allow-lists, which live in standards/*.toml so that every tool that checks
// the standards reads the one copy. Each table is held to its shape here before any rule reads
// it: a list that can't be read fails the gate rather than reading as one that allows nothing.
// This parses text alone; scripts/standards.ts reads the repository's files.

import { parse } from "smol-toml";

/** A signal allowed outside a chokepoint (`ALLOWED_SIGNALS`). */
export interface AllowedSignal {
  readonly code: RegExp;
  readonly why: string;
  /** How many places `code` matches, 1 unless given: any other count fails, 0 included. */
  readonly count?: number;
  /**
   * Text that names kills or child_process and runs or loads none: it allows only a kill by a
   * command line and child_process named outside an import, and doesn't make its file one that
   * signals.
   */
  readonly fixture?: boolean;
  /** The part of each match that is allowed, its first match within it, when not all of it. */
  readonly at?: RegExp;
}

/** A macro of another crate whose expansion a review read: the crates read, at their versions. */
export interface ForeignMacro {
  /** Each crate whose source was read, by name: the version, and its crates.io checksum. */
  readonly read: Readonly<Record<string, { readonly version: string; readonly checksum: string }>>;
  readonly reason: string;
}

type Reasons = Readonly<Record<string, string>>;

export interface StandardsLists {
  readonly SIGNAL_CHOKEPOINTS: Reasons;
  readonly PRODUCT_CHOKEPOINTS: readonly string[];
  readonly ALLOWED_SIGNALS: Readonly<Record<string, readonly AllowedSignal[]>>;
  readonly NON_SIGNALLING_CLOSES: Reasons;
  readonly FOREIGN_MACROS: Readonly<Record<string, ForeignMacro>>;
  readonly FUZZED_DECODERS: Reasons;
  readonly NOT_DECODERS: Reasons;
  readonly PUBLIC_BYTE_FIELDS: Reasons;
  readonly HEAVY_CRATES: readonly string[];
  readonly UNSAFE_MODULES: Reasons;
  readonly MACRO_MODULES: Reasons;
  readonly CFG_ALLOWED: Reasons;
  readonly CFG_VALUES: Readonly<Record<string, readonly string[]>>;
  readonly RUST_FLAG_EXEMPT: Reasons;
  readonly HEAVY_ALLOWED: Reasons;
  readonly HARNESS_CRATES: Reasons;
  readonly HARNESS_VOCABULARY: Readonly<
    Record<string, { readonly free: boolean; readonly why: string }>
  >;
  readonly HARNESS_NAMED: Readonly<
    Record<string, { readonly names: readonly string[]; readonly why: string }>
  >;
  readonly COUNTED_KILLS_TARGETS: readonly string[];
  readonly COVERED_ELSEWHERE: Reasons;
}

/** Each file under standards/, and the tables it holds, in the order it holds them. */
export const STANDARDS_FILES = {
  "signals.toml": [
    "PRODUCT_CHOKEPOINTS",
    "SIGNAL_CHOKEPOINTS",
    "ALLOWED_SIGNALS",
    "NON_SIGNALLING_CLOSES",
  ],
  "decoders.toml": ["FOREIGN_MACROS", "FUZZED_DECODERS", "NOT_DECODERS", "PUBLIC_BYTE_FIELDS"],
  "crates.toml": [
    "HEAVY_CRATES",
    "UNSAFE_MODULES",
    "CFG_ALLOWED",
    "CFG_VALUES",
    "MACRO_MODULES",
    "RUST_FLAG_EXEMPT",
    "HEAVY_ALLOWED",
    "HARNESS_CRATES",
    "HARNESS_VOCABULARY",
    "HARNESS_NAMED",
  ],
  "tests.toml": ["COUNTED_KILLS_TARGETS", "COVERED_ELSEWHERE"],
} as const satisfies Record<string, readonly (keyof StandardsLists)[]>;

/** A TOML table: an object that is neither a list nor a date, which TOML also parses to objects. */
function isTable(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v) && !(v instanceof Date);
}

class Table {
  readonly where: string;
  readonly value: unknown;

  constructor(where: string, value: unknown) {
    this.where = where;
    this.value = value;
  }

  fail(what: string): never {
    throw new Error(`${this.where} ${what}`);
  }

  at(key: string): Table {
    const name = /^[A-Za-z0-9_-]+$/.test(key) ? key : JSON.stringify(key);
    return new Table(`${this.where}.${name}`, this.entries()[key]);
  }

  entries(): Record<string, unknown> {
    const v = this.value;
    if (!isTable(v)) this.fail("must be a table.");
    return v;
  }

  keys(): string[] {
    return Object.keys(this.entries());
  }

  /** Fails if the table has a key outside `allowed` or lacks one of `required`. */
  only(allowed: readonly string[], required: readonly string[] = allowed): void {
    const keys = this.keys();
    const unknown = keys.filter((k) => !allowed.includes(k));
    if (unknown.length > 0) this.fail(`has ${unknown.join(", ")}, which no rule reads.`);
    const missing = required.filter((k) => !keys.includes(k));
    if (missing.length > 0) this.fail(`lacks ${missing.join(", ")}.`);
  }

  string(): string {
    if (typeof this.value !== "string") this.fail("must be a string.");
    return this.value;
  }

  boolean(): boolean {
    if (typeof this.value !== "boolean") this.fail("must be true or false.");
    return this.value;
  }

  count(): number {
    const v = this.value;
    if (typeof v !== "number" || !Number.isSafeInteger(v) || v < 1)
      this.fail("must be a whole number above 0.");
    return v;
  }

  pattern(): RegExp {
    const source = this.string();
    if (source === "") this.fail("must not be empty, which would match everywhere.");
    try {
      return new RegExp(source);
    } catch (error) {
      return this.fail(
        `isn't a pattern: ${error instanceof Error ? error.message : String(error)}`,
      );
    }
  }

  strings(): string[] {
    const v = this.value;
    if (!Array.isArray(v)) this.fail("must be a list of strings.");
    return v.map((_, i) => new Table(`${this.where}[${i}]`, v[i]).string());
  }

  map<T>(each: (entry: Table) => T): Record<string, T> {
    return Object.fromEntries(this.keys().map((k) => [k, each(this.at(k))]));
  }

  reasons(): Record<string, string> {
    return this.map((e) => e.string());
  }

  list(): Table[] {
    const v = this.value;
    if (!Array.isArray(v)) this.fail("must be a list of tables.");
    return v.map((item, i) => new Table(`${this.where}[${i}]`, item));
  }
}

function allowedSignal(entry: Table): AllowedSignal {
  entry.only(["code", "at", "why", "count", "fixture"], ["code", "why"]);
  const keys = entry.keys();
  return {
    code: entry.at("code").pattern(),
    ...(keys.includes("at") && { at: entry.at("at").pattern() }),
    why: entry.at("why").string(),
    ...(keys.includes("count") && { count: entry.at("count").count() }),
    ...(keys.includes("fixture") && { fixture: entry.at("fixture").boolean() }),
  };
}

function foreignMacro(entry: Table): ForeignMacro {
  entry.only(["read", "reason"]);
  return {
    read: entry.at("read").map((crate) => {
      crate.only(["version", "checksum"]);
      return {
        version: crate.at("version").string(),
        checksum: crate.at("checksum").string(),
      };
    }),
    reason: entry.at("reason").string(),
  };
}

/**
 * The lists, from the text of each file under standards/ by its name. A file missing, unreadable
 * as TOML, holding a table no rule reads or lacking one, or an entry of the wrong shape, throws,
 * naming the file and the key.
 */
export function parseLists(texts: Readonly<Record<string, string | undefined>>): StandardsLists {
  const tables = new Map<string, Table>();
  for (const [file, names] of Object.entries(STANDARDS_FILES)) {
    const where = `standards/${file}`;
    const text = texts[file];
    if (text === undefined) throw new Error(`${where} is missing.`);
    let parsed: unknown;
    try {
      parsed = parse(text);
    } catch (error) {
      throw new Error(
        `${where} isn't TOML: ${error instanceof Error ? error.message : String(error)}`,
        { cause: error },
      );
    }
    const root = new Table(where, parsed);
    root.only(names);
    for (const name of names)
      tables.set(name, new Table(`${where}: ${name}`, root.entries()[name]));
  }
  const table = (name: keyof StandardsLists): Table => {
    const found = tables.get(name);
    if (found === undefined) throw new Error(`No file under standards/ holds ${name}.`);
    return found;
  };

  return {
    SIGNAL_CHOKEPOINTS: table("SIGNAL_CHOKEPOINTS").reasons(),
    PRODUCT_CHOKEPOINTS: table("PRODUCT_CHOKEPOINTS").strings(),
    ALLOWED_SIGNALS: table("ALLOWED_SIGNALS").map((file) => file.list().map(allowedSignal)),
    NON_SIGNALLING_CLOSES: table("NON_SIGNALLING_CLOSES").reasons(),
    FOREIGN_MACROS: table("FOREIGN_MACROS").map(foreignMacro),
    FUZZED_DECODERS: table("FUZZED_DECODERS").reasons(),
    NOT_DECODERS: table("NOT_DECODERS").reasons(),
    PUBLIC_BYTE_FIELDS: table("PUBLIC_BYTE_FIELDS").reasons(),
    HEAVY_CRATES: table("HEAVY_CRATES").strings(),
    UNSAFE_MODULES: table("UNSAFE_MODULES").reasons(),
    MACRO_MODULES: table("MACRO_MODULES").reasons(),
    CFG_ALLOWED: table("CFG_ALLOWED").reasons(),
    CFG_VALUES: table("CFG_VALUES").map((values) => values.strings()),
    RUST_FLAG_EXEMPT: table("RUST_FLAG_EXEMPT").reasons(),
    HEAVY_ALLOWED: table("HEAVY_ALLOWED").reasons(),
    HARNESS_CRATES: table("HARNESS_CRATES").reasons(),
    HARNESS_VOCABULARY: table("HARNESS_VOCABULARY").map((name) => {
      name.only(["free", "why"]);
      return { free: name.at("free").boolean(), why: name.at("why").string() };
    }),
    HARNESS_NAMED: table("HARNESS_NAMED").map((file) => {
      file.only(["names", "why"]);
      return { names: file.at("names").strings(), why: file.at("why").string() };
    }),
    COUNTED_KILLS_TARGETS: table("COUNTED_KILLS_TARGETS").strings(),
    COVERED_ELSEWHERE: table("COVERED_ELSEWHERE").reasons(),
  };
}
