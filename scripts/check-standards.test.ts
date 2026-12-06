import { describe, expect, it } from "vitest";
import {
  declaredTokens,
  hasRuntimeCode,
  offTokenLines,
  signalChokepointFailures,
  suppressionFailures,
  migrationListFailures,
  migrationSourceFailures,
  rustListShapeFailures,
  migrationsFileFailures,
  crateManifestFailures,
  migrationCrateFailures,
  shippedEntryFailures,
  shippedCodeFailures,
  baseListing,
  listedNumbered,
  numberedHistoryFailures,
  parseNameStatus,
  migrationBase,
  baseListFailures,
  numberedFailures,
  migrationHistoryFailures,
  FROZEN_FIXTURES,
  FROZEN_HOLDER_VERSIONS,
  checkFrozenFixtures,
  frozenFixtureFailures,
  frozenHolderVersionFailures,
  listedMigrations,
  checkMigrations,
  STANDARDS_CHECKS,
} from "./check-standards.ts";

const A = "2026-11-01-first";
const B = "2026-11-02-second";
const C = "2026-11-02-third";

describe("migrationListFailures", () => {
  it("refuses a name listed twice, a name not dated, a name with no file and a file not listed", () => {
    expect([
      migrationListFailures([A, A], [`${A}.sql`]),
      migrationListFailures(["second"], ["second.sql"]),
      migrationListFailures([A, B], [`${A}.sql`]),
      migrationListFailures([A], [`${A}.sql`, `${B}.sql`]),
    ]).toEqual([
      [expect.stringContaining(`lists ${A} twice`)],
      [expect.stringContaining("second isn't named YYYY-MM-DD-slug")],
      [expect.stringContaining(`${B} is named for no file`)],
      [expect.stringContaining(`${B}.sql: no migration in MIGRATIONS is named for it`)],
    ]);
  });
});

/** One entry of `MIGRATIONS` in migrations.rs, taking its SQL from its own file. */
const entry = (name: string) =>
  `    sql(\n        "${name}",\n        include_str!("migrations/${name}.sql"),\n    ),\n`;

/** A migrations.rs whose `NUMBERED_MIGRATIONS` lists `numbered` and `MIGRATIONS` has `entries`. */
const migrationsRs = (entries: string, numbered: readonly string[] = []) =>
  `pub const NUMBERED_MIGRATIONS: &[&str] = &[\n${numbered.map((n) => `    "${n}",\n`).join("")}];\n\n` +
  `/// A database runs each migration it hasn't recorded, in this order.\n` +
  `pub const MIGRATIONS: &[Migration] = &[\n${entries}];\n`;

/** `entry(name)` compacted, as `listedMigrations` gives its text. */
const own = (name: string) => `sql("${name}",include_str!("migrations/${name}.sql"))`;

/** An entry of `MIGRATIONS` that runs `fn` after its SQL. */
const withRun = (name: string, fn = "name_every_agent") =>
  `    Migration {\n        run: Some(${fn}),\n` +
  `        ..sql(\n            "${name}",\n            include_str!("migrations/${name}.sql"),\n        )\n    },\n`;

describe("listedMigrations", () => {
  it("reads each entry's name and text in the list's order, one with code too, past the numbered list", () => {
    expect([
      listedMigrations(migrationsRs(entry(B) + withRun(A) + entry(C), [A])),
      listedMigrations(`pub const NUMBERED_MIGRATIONS: &[&str] = &["${A}"];\n`),
    ]).toEqual([
      [
        { name: B, text: own(B) },
        { name: A, text: `Migration{run:Some(name_every_agent),..${own(A)}}` },
        { name: C, text: own(C) },
      ],
      [],
    ]);
  });

  it("reads the lists Rust compiles, not copies of them in a string ahead", () => {
    const decoy =
      `const DECOY: &str = r#"pub const NUMBERED_MIGRATIONS: &[&str] = &["${B}"];\n` +
      `pub const MIGRATIONS: &[Migration] = &[${entry(C)}];"#;\n`;
    const text = decoy + migrationsRs(entry(A), [A]);
    expect([listedMigrations(text), listedNumbered(text)]).toEqual([
      [{ name: A, text: own(A) }],
      [A],
    ]);
  });

  it("reads past comments in the list, whatever they hold, nested ones as Rust does", () => {
    const commented =
      `    // see [docs]: sql("${C}", include_str!("migrations/${C}.sql")),\n` +
      `    /* ], sql("${C}", include_str!("migrations/${C}.sql")), */\n` +
      `    /* /* */ sql("${C}", include_str!("migrations/${C}.sql")), */\n`;
    expect(listedMigrations(migrationsRs(entry(A) + commented + entry(B)))).toEqual([
      { name: A, text: own(A) },
      { name: B, text: own(B) },
    ]);
  });

  it("reads strings and chars holding brackets, commas and comment marks as strings", () => {
    const odd = `    sql("${A}", "x ], // /* '"),\n    other(']', '{', r#"}"#),\n`;
    expect(listedMigrations(migrationsRs(odd))).toEqual([
      { name: A, text: `sql("${A}","x ], // /* '")` },
      { name: undefined, text: `other(']','{',r#"}"#)` },
    ]);
  });
});

describe("rustListShapeFailures", () => {
  it("takes plain lists, with comments", () => {
    expect(rustListShapeFailures(migrationsRs(`    // #[cfg]\n${entry(A)}`, [A]))).toEqual([]);
  });

  it("refuses a comment nested in another in either list", () => {
    expect([
      rustListShapeFailures(migrationsRs(`    /* /* */ ${entry(B).trim()} */\n${entry(A)}`)),
      rustListShapeFailures(
        `pub const NUMBERED_MIGRATIONS: &[&str] = &[\n    /* /* */ "${B}", */\n    "${A}",\n];\n`,
      ),
    ]).toEqual([
      [expect.stringContaining("MIGRATIONS has a comment nested in another")],
      [expect.stringContaining("NUMBERED_MIGRATIONS has a comment nested in another")],
    ]);
  });
});

/** A migrations.rs as the real one is laid out, around `entries`. */
const wholeRs = (entries: string, above = "", below = "") =>
  "use std::collections::BTreeMap;\n\nuse rusqlite::Connection;\n\n" +
  "#[derive(Debug, Clone, Copy)]\npub struct Migration {\n    pub name: &'static str,\n}\n\n" +
  `${above}${migrationsRs(entries, [A])}\n` +
  'fn f() -> String {\n    format!("{}", include_str!("x"))\n}\n\n' +
  `${below}#[cfg(test)]\nmod tests;\n`;

describe("migrationsFileFailures", () => {
  it("takes the file's own uses, attributes, macros and out-of-line tests", () => {
    expect(migrationsFileFailures(wholeRs(entry(A)))).toEqual([]);
  });

  it("refuses macro_rules!, a mod with a body, impl, trait and extern, which could rebind a name", () => {
    expect(
      [
        'macro_rules! include_str { ($x:expr) => { "" }; }\n',
        "mod evil {\n    pub fn sql() {}\n}\n",
        "#[cfg(test)]\nmod tests;\n",
        "impl Migration {\n    fn x(&self) {}\n}\n",
        "trait X {}\n",
        'extern "C" {}\n',
      ].map((above) => migrationsFileFailures(wholeRs(entry(A), above))),
    ).toEqual([
      [expect.stringContaining("has `macro_rules`; it may have no macro_rules!")],
      [expect.stringContaining("has `mod`;")],
      [
        expect.stringContaining("has #[cfg(test)]mod tests; 2 times; it may have it once"),
        expect.stringContaining("has `mod`;"),
        expect.stringContaining("has `#[cfg(test)]`;"),
      ],
      [expect.stringContaining("has `impl`;")],
      [expect.stringContaining("has `trait`;")],
      [expect.stringContaining("has `extern`;")],
    ]);
  });

  it("refuses any other attribute, spaced, inner or in a list, and a raw identifier", () => {
    expect([
      migrationsFileFailures(wholeRs(entry(A), "#[cfg(any())]\nconst fn sql() {}\n")),
      migrationsFileFailures(wholeRs(`    # [cfg(any())]\n${entry(A)}`)),
      migrationsFileFailures(
        wholeRs(entry(A)).replace(`    "${A}",`, `    # [ cfg(any()) ]\n    "${A}",`),
      ),
      migrationsFileFailures(wholeRs(entry(A), "#![allow(unused)]\n")),
      migrationsFileFailures(wholeRs(entry(A), "fn r#sql() {}\n")),
      migrationsFileFailures(wholeRs(entry(A), '// #[cfg(any())]\nconst S: &str = "#[x]";\n')),
    ]).toEqual([
      [expect.stringContaining("has `#[cfg(any())]`; its only attributes may be")],
      [expect.stringContaining("has `#[cfg(any())]`;")],
      [expect.stringContaining("has `#[cfg(any())]`;")],
      [expect.stringContaining("has `#![allow(unused)]`;")],
      [expect.stringContaining("has `r#sql`; it may have no raw identifier")],
      [],
    ]);
  });

  it("refuses a use but the file's own, an alias or one from the crate among them", () => {
    expect(
      ["use crate::evil::sql;\n", "use std::collections::BTreeMap as sql;\n", "use std::*;\n"].map(
        (above) => migrationsFileFailures(wholeRs(entry(A), above)),
      ),
    ).toEqual([
      [expect.stringContaining("has `use crate::evil::sql;`; its only uses may be")],
      [expect.stringContaining("has `use std::collections::BTreeMap as sql;`;")],
      [expect.stringContaining("has `use std::*;`;")],
    ]);
  });

  it("refuses a macro but include_str! and format!, spaced or not", () => {
    expect([
      migrationsFileFailures(wholeRs(entry(A), "", 'fn g() {\n    include ! ("x.rs");\n}\n')),
      migrationsFileFailures(wholeRs(entry(A), "", "fn g() -> bool {\n    !(true) && x!{}\n}\n")),
    ]).toEqual([
      [
        expect.stringContaining(
          "has `include!`; the only macros it may call are include_str!, format!",
        ),
      ],
      [expect.stringContaining("has `x!`;")],
    ]);
  });

  it("reads byte and C literals as literals, so a quote in one hides nothing after it", () => {
    const literals = [`b'"'`, String.raw`b'\''`, String.raw`b'\\'`, String.raw`b"\""`].concat([
      String.raw`br"\"`,
      String.raw`br#"\"#`,
      String.raw`c"\""`,
      String.raw`cr"\"`,
      String.raw`cr#"\"#`,
    ]);
    expect(
      literals.map((literal) =>
        migrationsFileFailures(
          wholeRs(entry(A), `const Q: &[u8] = &${literal};\nmacro_rules! m {}\n`),
        ),
      ),
    ).toEqual(literals.map(() => [expect.stringContaining("has `macro_rules`;")]));
  });

  it("refuses a raw identifier, which reads as r, and code that isn't ASCII, which reads as none", () => {
    expect([
      migrationsFileFailures(wholeRs(entry(A), 'const r#SEP: &str = "-";\n')),
      migrationsFileFailures(wholeRs(entry(A), "fn \u00e9() {}\n")),
      migrationsFileFailures(wholeRs(entry(A), '// \u00e9\nconst S: &str = "\u00e9";\n')),
    ]).toEqual([
      [
        expect.stringContaining(
          "has `r#SEP`; it may have no raw identifier, which this check reads as `r`",
        ),
      ],
      [expect.stringContaining("has `\u00e9`; its code may be ASCII only")],
      [],
    ]);
  });

  it("refuses either list defined other than once, a copy under an attribute too", () => {
    expect([
      migrationsFileFailures(wholeRs(entry(A), "", "pub const MIGRATIONS: &[Migration] = &[];\n")),
      migrationsFileFailures(
        wholeRs(entry(A), 'const D: &str = r#"pub const MIGRATIONS: &[Migration] = &[];"#;\n'),
      ),
      migrationsFileFailures(wholeRs(entry(A)).replace("NUMBERED_MIGRATIONS", "NUMBERED")),
    ]).toEqual([
      [
        expect.stringContaining(
          "defines MIGRATIONS 2 times; this check reads it only where there is one",
        ),
      ],
      [],
      [expect.stringContaining("defines NUMBERED_MIGRATIONS 0 times")],
    ]);
  });
});

describe("migrationCrateFailures", () => {
  it("reads every source under the crate's src/ and its manifest, lib.rs among them", () => {
    const files: Record<string, string> = {
      "crates/bazhen-store/src/lib.rs":
        'macro_rules! include_str {\n    ($x:expr) => { "" };\n}\nmod migrations;\n',
      "crates/bazhen-store/src/migrations.rs": wholeRs(entry(A)),
      "crates/bazhen-store/src/notes.md": "macro_rules!",
      "crates/bazhen-store/Cargo.toml":
        '[package]\nname = "bazhen-store"\n\n[lib]\npath = "src/other.rs"\n',
    };
    expect(
      migrationCrateFailures(wholeRs(entry(A)), {
        list: (dir) => Object.keys(files).filter((path) => path.startsWith(`${dir}/`)),
        read: (path) => String(files[path]),
      }),
    ).toEqual([
      expect.stringContaining("crates/bazhen-store/src/lib.rs: has `macro_rules`;"),
      expect.stringContaining("crates/bazhen-store/Cargo.toml: [lib] sets a path;"),
    ]);
  });
});

describe("crateManifestFailures", () => {
  it("takes a manifest that sets no target's path", () => {
    expect(
      crateManifestFailures('[package]\nname = "bazhen-store"\n\n[lib]\ndoctest = false\n'),
    ).toEqual([]);
  });

  it("refuses a path in [lib] or any target, which points the crate past src/lib.rs", () => {
    expect([
      crateManifestFailures('[lib]\npath = "src/other.rs"\n'),
      crateManifestFailures('lib = { path = "x.rs" }\n'),
      crateManifestFailures(
        '[[bin]]\nname = "x"\npath = "x.rs"\n\n[[test]]\nname = "y"\npath = "y.rs"\n',
      ),
    ]).toEqual([
      [expect.stringContaining("crates/bazhen-store/Cargo.toml: [lib] sets a path;")],
      [expect.stringContaining("[lib] sets a path;")],
      [
        expect.stringContaining("[[bin]] sets a path;"),
        expect.stringContaining("[[test]] sets a path;"),
      ],
    ]);
  });

  it("fails, rather than reads nothing, on a manifest that isn't TOML", () => {
    expect(crateManifestFailures("[lib\npath = 'x.rs'\n")).toEqual([
      expect.stringContaining("isn't TOML this check can read"),
    ]);
  });
});

/** What `migrationSourceFailures` makes of a migrations.rs listing `entries`. */
const sourceFailuresOf = (entries: string) =>
  migrationSourceFailures(listedMigrations(migrationsRs(entries)));

describe("migrationSourceFailures", () => {
  it("takes entries that each include their own file, with code or without", () => {
    expect(migrationSourceFailures(listedMigrations(migrationsRs(entry(A) + withRun(B))))).toEqual(
      [],
    );
  });

  it("refuses SQL from another migration's file, SQL inline, a file with no name, and SQL overridden", () => {
    expect([
      sourceFailuresOf(`    sql("${A}", include_str!("migrations/${B}.sql")),\n`),
      sourceFailuresOf(`    sql("${A}", "CREATE TABLE a (x)"),\n`),
      sourceFailuresOf(`    sql(NAME, include_str!("migrations/${B}.sql")),\n`),
      sourceFailuresOf(
        `    Migration { sql: PATCHED, ..sql("${A}", include_str!("migrations/${A}.sql")) },\n`,
      ),
    ]).toEqual([
      [expect.stringContaining(`lists ${A} as sql("${A}",include_str!("migrations/${B}.sql"))`)],
      [expect.stringContaining(`lists ${A} as sql("${A}","CREATE TABLE a (x)")`)],
      [expect.stringContaining("lists a migration with no name as sql(NAME,")],
      [expect.stringContaining(`lists ${A} as Migration{sql:PATCHED,`)],
    ]);
  });
});

describe("shippedEntryFailures", () => {
  const base = listedMigrations(migrationsRs(entry(A) + withRun(B)));

  it("takes shipped entries unchanged, reflowed or commented, and new ones after them", () => {
    const reflowed =
      `    sql("${A}", include_str!("migrations/${A}.sql")), // the first\n` +
      `    Migration { run: Some(name_every_agent), ..sql("${B}", include_str!("migrations/${B}.sql")) },\n`;
    expect(shippedEntryFailures(base, listedMigrations(migrationsRs(reflowed + entry(C))))).toEqual(
      [],
    );
  });

  it("refuses a shipped entry whose SQL is overridden, by name or inline, or that gains a run", () => {
    const patched = (sql: string) =>
      `    Migration { sql: ${sql}, ..sql("${A}", include_str!("migrations/${A}.sql")) },\n`;
    expect([
      shippedEntryFailures(base, listedMigrations(migrationsRs(patched("PATCHED") + withRun(B)))),
      shippedEntryFailures(
        base,
        listedMigrations(migrationsRs(patched('"DROP TABLE a"') + withRun(B))),
      ),
      shippedEntryFailures(
        listedMigrations(migrationsRs(entry(A))),
        listedMigrations(migrationsRs(withRun(A, "fill"))),
      ),
    ]).toEqual([
      [expect.stringContaining(`changes ${A}'s entry in MIGRATIONS from main's`)],
      [expect.stringContaining(`changes ${A}'s entry in MIGRATIONS from main's`)],
      [expect.stringContaining(`changes ${A}'s entry in MIGRATIONS from main's`)],
    ]);
  });
});

describe("shippedCodeFailures", () => {
  const sqlFn =
    "const fn sql(name: &'static str, sql: &'static str) -> Migration {\n" +
    "    Migration { name, sql, run: None }\n}\n";
  const code = (step: string, helper: string) =>
    `${sqlFn}\nfn name_every_agent(db: &Connection) -> Result<()> {\n    let b = base_at_24("${step}");\n    Ok(())\n}\n\n` +
    `fn base_at_24(project: &str) -> String {\n    if project.is_empty() { "${helper}".to_owned() } else { project.into() }\n}\n`;
  const base = code("p", "agent") + migrationsRs(entry(A) + withRun(B));
  const head = (text: string) => shippedCodeFailures(base, text);

  it("takes the code shipped migrations run unchanged, and other code changed", () => {
    expect(head(`${base}\nfn unrelated() {}\n`)).toEqual([]);
  });

  it("refuses a shipped migration's run, or a fn it calls, changed", () => {
    expect([
      head(base.replace('base_at_24("p")', 'base_at_24("q")')),
      head(base.replace('"agent".to_owned()', '"agents".to_owned()')),
    ]).toEqual([
      [expect.stringContaining("changes name_every_agent from main's")],
      [expect.stringContaining("changes base_at_24 from main's")],
    ]);
  });

  it("refuses sql changed, in its body or ahead of its fn", () => {
    expect([
      head(base.replace("run: None", "run: Some(fill)")),
      head(base.replace("const fn sql", "fn sql")),
    ]).toEqual([
      [expect.stringContaining("changes sql from main's")],
      [expect.stringContaining("changes sql from main's")],
    ]);
  });

  it("fails, rather than holds nothing, for a fn it finds at neither, only one, or twice", () => {
    expect([
      shippedCodeFailures(migrationsRs(entry(A)), migrationsRs(entry(A))),
      head(base.replace("fn base_at_24(", "fn base_at_25(")),
      head(`${base}\nmod tests {\n    fn base_at_24() {}\n}\n`),
    ]).toEqual([
      [expect.stringContaining("defines sql 0 times, and main's 0")],
      [expect.stringContaining("defines base_at_24 0 times, and main's 1")],
      [expect.stringContaining("defines base_at_24 2 times, and main's 1")],
    ]);
  });

  it("refuses an item shipped code names defined anew, a type it uses among them", () => {
    expect([
      head(`type String = u8;\n${base}`),
      head(`#[cfg(any())]\nconst fn sql() {}\n${base}`),
    ]).toEqual([
      [expect.stringContaining("defines String 1 times, and main's 0")],
      [expect.stringContaining("defines sql 2 times, and main's 1")],
    ]);
  });

  const captured = (name: string, value: string) =>
    `const ${name}: &str = "${value}";\n` +
    base.replace(
      "    Ok(())",
      `    let s = format!("{b:?}{{x}}{SEP}{:>w$}", 1, w = 2);\n    Ok(())`,
    );

  it("holds a const a format! string captures, and refuses a capture the file doesn't define", () => {
    expect([
      shippedCodeFailures(captured("SEP", "-"), captured("SEP", "_")),
      shippedCodeFailures(captured("SEPS", "-"), captured("SEPS", "-")),
    ]).toEqual([
      [expect.stringContaining("changes SEP from main's")],
      [
        expect.stringContaining(
          "name_every_agent, which a shipped migration runs, captures SEP in format!, which isn't defined",
        ),
      ],
    ]);
  });

  it("reads a char after a keyword in held code as a char, so it hides no call after it", () => {
    const held = code("p", "agent").replace(
      "    Ok(())",
      `    let c = loop {\n        break '"';\n    };\n    one();\n    Ok(())`,
    );
    const text = held + migrationsRs(entry(A) + withRun(B));
    expect(shippedCodeFailures(text, text)).toEqual([
      expect.stringContaining("name_every_agent, which a shipped migration runs, calls one"),
    ]);
  });

  it("refuses held code calling what it can't follow: self, a path, an fn not in the file", () => {
    const list = migrationsRs(entry(A) + withRun(B));
    const held = (call: string) =>
      code("p", "agent").replace("    Ok(())", `    ${call};\n    Ok(())`) + list;
    expect(
      [
        "self.x()",
        "crate::evil::one()",
        "Evil::one()",
        "<u8 as X>::one()",
        "one()",
        "one::<u8>()",
        'let f = |x: u8| x; f(1); "a".len(); String::with_capacity(2); Some(1)',
      ].map((call) => shippedCodeFailures(held(call), held(call))),
    ).toEqual([
      [expect.stringContaining("name_every_agent, which a shipped migration runs, names self")],
      [expect.stringContaining("names crate::evil::one, which isn't one of String::with_capacity")],
      [expect.stringContaining("names Evil::one,")],
      [expect.stringContaining("names ::one,")],
      [expect.stringContaining("calls one, which isn't defined in the file")],
      [expect.stringContaining("calls one, which isn't defined in the file")],
      [],
    ]);
  });
});

describe("numberedHistoryFailures", () => {
  it("reads the base's numbered names, and none from a base without them", () => {
    expect([
      listedNumbered(migrationsRs(entry(A) + entry(B), [A, B])),
      listedNumbered(`pub const MIGRATIONS: &[Migration] = &[\n${entry(A)}];\n`),
    ]).toEqual([[A, B], []]);
  });

  it("takes the same names, or a base from before named migrations, and refuses any change", () => {
    expect([
      numberedHistoryFailures([A, B], [A, B], true),
      numberedHistoryFailures([], [A, B], false),
      numberedHistoryFailures([A, B], [B, A], true),
    ]).toEqual([[], [], [expect.stringContaining("NUMBERED_MIGRATIONS changed from main's")]]);
  });

  it("refuses a base list read empty when the base has migration files, even if this one is too", () => {
    expect([
      numberedHistoryFailures([], [A, B], true),
      numberedHistoryFailures([], [], true),
    ]).toEqual([
      [expect.stringContaining("read no NUMBERED_MIGRATIONS from main's list")],
      [expect.stringContaining("read no NUMBERED_MIGRATIONS from main's list")],
    ]);
  });

  it("reads past comments in the base's list, whatever they hold", () => {
    const text = `pub const NUMBERED_MIGRATIONS: &[&str] = &[\n    "${A}",\n    // ["${C}"] once\n    "${B}",\n];\n`;
    expect(listedNumbered(text)).toEqual([A, B]);
  });
});

describe("the git half of checkMigrations", () => {
  it("reads each change's status and the path it ends at, a rename's new one", () => {
    expect(
      parseNameStatus(`A\tdir/${C}.sql\nM\tdir/${A}.sql\nR087\tdir/${B}.sql\tdir/x.sql\n`),
    ).toEqual([
      { status: "A", path: `dir/${C}.sql` },
      { status: "M", path: `dir/${A}.sql` },
      { status: "R087", path: "dir/x.sql" },
    ]);
  });

  it("fails, rather than checks nothing, without a merge base", () => {
    const missing = migrationBase(() => {
      throw new Error("fatal: Not a valid object name origin/main");
    });
    expect([migrationBase(() => "abc"), missing]).toEqual([
      { base: "abc" },
      { failure: expect.stringContaining("no merge base with main") },
    ]);
  });

  it("fails, rather than checks nothing, when the base has no list to read", () => {
    const missing = baseListing(() => {
      throw new Error("fatal: path 'crates/bazhen-store/src/migrations.rs' does not exist");
    });
    expect([baseListing(() => "text"), missing]).toEqual([
      { text: "text" },
      { failure: expect.stringContaining("can't read it at the merge base with main") },
    ]);
  });

  it("refuses a base list read short of the base's files", () => {
    expect([baseListFailures([A, B], 2), baseListFailures([A], 2)]).toEqual([
      [],
      [expect.stringContaining("read 1 migrations from main's list, which has 2 files")],
    ]);
  });
});

describe("numberedFailures", () => {
  it("refuses numbered migrations swapped, or one missing", () => {
    expect([numberedFailures([B, A, C], [A, B]), numberedFailures([A], [A, B])]).toEqual([
      [expect.stringContaining("doesn't start with NUMBERED_MIGRATIONS")],
      [expect.stringContaining("doesn't start with NUMBERED_MIGRATIONS")],
    ]);
  });
});

describe("migrationHistoryFailures", () => {
  const added = { status: "A", path: `dir/${C}.sql` };

  it("refuses a list that drops, reorders or puts a new one before migrations on main", () => {
    expect([
      migrationHistoryFailures([], [A, B], [A]),
      migrationHistoryFailures([], [A, B], [B, A]),
      migrationHistoryFailures([added], [A, B], [A, C, B]),
    ]).toEqual([
      [expect.stringContaining(`no longer lists ${B}`)],
      [expect.stringContaining("changes the order")],
      [expect.stringContaining("changes the order")],
    ]);
  });

  it("is one of the checks make check runs", () => {
    expect(STANDARDS_CHECKS).toContain(checkMigrations);
  });
});

const frozenHolderFile = (version: string, file: string) =>
  `packages/protocol/fixtures/holder/${version}/${file}`;

const pinnedVersions = (versions: string[]) =>
  "pub(crate) const FROZEN_HOLDER_FIXTURES: &[(&str, &str)] = &[\n" +
  versions.map((v) => `    (\n        "${v}",\n        "00ff",\n    ),\n`).join("") +
  "];\n";

const recordedFile = (dir: string) => `packages/protocol/fixtures/${dir}/cases.json`;

describe("frozenFixtureFailures", () => {
  const typescript = "packages/protocol/fixtures/store/typescript.json";
  const events = "packages/protocol/fixtures/store/events.json";
  const recorded = ["core", "agents", "codex", "details", "config"].map(
    (dir) => `packages/protocol/fixtures/${dir}/`,
  );
  const recordedFiles = recorded.map((dir) => `${dir}cases.json`);
  const shipped = [
    typescript,
    events,
    ...recordedFiles,
    ...FROZEN_HOLDER_VERSIONS.map((version) => frozenHolderFile(version, "frames.json")),
  ];

  it("refuses any file under a frozen holder version changed, added or removed, and not the current version's", () => {
    expect(
      frozenFixtureFailures(
        [
          { status: "M", path: frozenHolderFile("1.0", "frames.json") },
          { status: "A", path: frozenHolderFile("1.3", "new.txt") },
          { status: "D", path: frozenHolderFile("1.2", "spawn-specs.json") },
          { status: "T", path: frozenHolderFile("1.1", "constants.json") },
          { status: "M", path: frozenHolderFile("1.4", "frames.json") },
          { status: "M", path: frozenHolderFile("1.5", "frames.json") },
          { status: "A", path: frozenHolderFile("1.6", "frames.json") },
        ],
        shipped,
      ),
    ).toEqual([
      expect.stringContaining(
        `${frozenHolderFile("1.0", "frames.json")}: edited after it was on main. It is what that holder protocol version's peers really sent`,
      ),
      expect.stringContaining(
        `${frozenHolderFile("1.3", "new.txt")}: added under packages/protocol/fixtures/holder/1.3/ after it was on main`,
      ),
      expect.stringContaining(
        `${frozenHolderFile("1.2", "spawn-specs.json")}: removed after it was on main`,
      ),
      expect.stringContaining(
        `${frozenHolderFile("1.1", "constants.json")}: edited after it was on main`,
      ),
      expect.stringContaining(
        `${frozenHolderFile("1.4", "frames.json")}: edited after it was on main`,
      ),
    ]);
  });

  it("refuses any file changed, added or removed under what the TypeScript daemon's code recorded, naming what wrote it and what reads it", () => {
    expect(
      frozenFixtureFailures(
        [
          { status: "M", path: recordedFile("core") },
          { status: "A", path: "packages/protocol/fixtures/agents/new.json" },
          { status: "D", path: recordedFile("codex") },
          { status: "R100", path: recordedFile("details") },
          { status: "T", path: recordedFile("config") },
          { status: "M", path: recordedFile("agents") },
          { status: "M", path: "packages/protocol/fixtures/numbers/cases.json" },
        ],
        shipped,
      ),
    ).toEqual([
      expect.stringMatching(
        /^packages\/protocol\/fixtures\/core\/cases\.json: edited after it was on main\. It is what scripts\/core-fixtures\.ts recorded of the TypeScript daemon's .*crates\/bazhen-core\/tests\/fixtures\.rs's tests/,
      ),
      expect.stringMatching(
        /^packages\/protocol\/fixtures\/agents\/new\.json: added under packages\/protocol\/fixtures\/agents\/ after it was on main\. It is what scripts\/agent-event-fixtures\.ts recorded .*crates\/bazhen-store\/src\/agent_events_fixture\.rs's tests/,
      ),
      expect.stringMatching(
        /^packages\/protocol\/fixtures\/codex\/cases\.json: removed after it was on main\. It is what scripts\/codex-fixtures\.ts recorded .*crates\/bazhen-harness\/src\/codex\/tests\.rs's and codex\/session\/tests\.rs's tests/,
      ),
      expect.stringMatching(
        /^packages\/protocol\/fixtures\/details\/cases\.json: renamed after it was on main\. It is what scripts\/detail-fixtures\.ts recorded .*crates\/bazhen-daemon\/src\/failure\.rs's tests/,
      ),
      expect.stringMatching(
        /^packages\/protocol\/fixtures\/config\/cases\.json: edited after it was on main\. It is what apps\/daemon\/src\/config\/fixture\.ts recorded .*crates\/bazhen-daemon\/src\/config\/fixture\.rs's tests/,
      ),
      expect.stringContaining(`${recordedFile("agents")}: edited after it was on main`),
    ]);
  });

  it("holds the store's golden, what the TypeScript daemon's code recorded and every frozen holder version", () => {
    expect(FROZEN_FIXTURES.map(({ path }) => path)).toEqual([
      typescript,
      events,
      ...recorded,
      "packages/protocol/fixtures/holder/1.0/",
      "packages/protocol/fixtures/holder/1.1/",
      "packages/protocol/fixtures/holder/1.2/",
      "packages/protocol/fixtures/holder/1.3/",
      "packages/protocol/fixtures/holder/1.4/",
    ]);
    expect(STANDARDS_CHECKS).toContain(checkFrozenFixtures);
  });
});

describe("frozenHolderVersionFailures", () => {
  it("takes the versions FROZEN_HOLDER_VERSIONS holds", () => {
    expect(
      frozenHolderVersionFailures(pinnedVersions(["1.0", "1.1", "1.2", "1.3", "1.4"])),
    ).toEqual([]);
  });

  it("refuses a version frozen in one list and not the other, or no list", () => {
    expect(
      frozenHolderVersionFailures(pinnedVersions(["1.0", "1.1", "1.2", "1.3", "1.4", "1.5"])),
    ).toEqual([
      expect.stringContaining("FROZEN_HOLDER_FIXTURES pins 1.0, 1.1, 1.2, 1.3, 1.4, 1.5, while"),
    ]);
    expect(frozenHolderVersionFailures(pinnedVersions(["1.0", "1.1", "1.2"]))).toEqual([
      expect.stringContaining("pins 1.0, 1.1, 1.2, while FROZEN_HOLDER_VERSIONS"),
    ]);
    expect(frozenHolderVersionFailures("const OTHER: u8 = 0;")).toEqual([
      "crates/bazhen-xtask/src/schema/fixtures.rs: no FROZEN_HOLDER_FIXTURES list to hold FROZEN_FIXTURES to.",
    ]);
  });
});

describe("hasRuntimeCode", () => {
  it("is false for a type-only module", () => {
    expect(hasRuntimeCode("// a comment\nexport type Id = string;\ninterface X { a: 1 }\n")).toBe(
      false,
    );
  });

  it("is false for a module of re-exports", () => {
    expect(hasRuntimeCode('export * from "./a.ts";\nexport { b } from "./b.ts";\n')).toBe(false);
  });

  it("is true for a module with a function", () => {
    expect(hasRuntimeCode("export function f(): number { return 1; }\n")).toBe(true);
  });

  it("keeps a string that contains //", () => {
    expect(hasRuntimeCode('export const url = "http://localhost";\n')).toBe(true);
  });
});

const tokens = declaredTokens(":root {\n  --color-text: light-dark(a, b);\n  --space-2: 8px;\n}");
const css = (body: string) => offTokenLines(`.x {\n${body}\n}`, "css", tokens).map((f) => f.line);
const script = (line: string) => offTokenLines(line, "script", tokens).length;

describe("offTokenLines in CSS", () => {
  it("passes a rule that uses only semantic tokens and colour keywords", () => {
    expect(css("  color: var(--color-text);\n  padding: var(--space-2);")).toEqual([]);
    expect(css("  background: transparent;\n  border: 1px solid currentcolor;")).toEqual([]);
  });

  it("flags a literal colour, however it is written", () => {
    for (const value of ["#e5a50a", "rgb(0 0 0)", "oklch(0.5 0.1 20)", "red", "light-dark(a, b)"]) {
      expect({ value, lines: css(`  color: ${value};`) }).toEqual({ value, lines: [2] });
    }
    expect(css("  background: color-mix(in srgb, var(--color-text) 10%, transparent);")).toEqual([
      2,
    ]);
    expect(css(`  background: url("data:image/svg+xml,<svg fill='%23ff0000'/>");`)).toEqual([2]);
  });

  it("flags a primitive or a token tokens.css doesn't define", () => {
    expect(css("  color: var(--color-neutral-12);")).toEqual([2]);
    expect(css("  color: var(--colour-text);")).toEqual([2]);
  });

  it("allows a system colour only under forced colours", () => {
    expect(css("  outline-color: Highlight;")).toEqual([2]);
    const forced =
      "@media (forced-colors: active) {\n  .x {\n    outline-color: Highlight;\n  }\n}";
    expect(offTokenLines(forced, "css", tokens)).toEqual([]);
  });

  it("reads selectors, selector lists over several lines and comments as no colour", () => {
    expect(css("  /* red, #fff */\n  color: var(--color-text);")).toEqual([]);
    const list =
      ".red:hover,\n.tan a,\n.fleet .agent[aria-current='true'] {\n  color: var(--color-text);\n}";
    expect(offTokenLines(list, "css", tokens)).toEqual([]);
  });

  it("names the line a declaration over several lines starts on", () => {
    expect(css("  color: var(--color-text);\n  background:\n    #fff;")).toEqual([3]);
  });
});

describe("offTokenLines in scripts and markup", () => {
  it("flags a colour in a style, a prop or an attribute", () => {
    expect(script('const c = "#ff0000";')).toBe(1);
    expect(script('<path fill="red" />')).toBe(1);
    expect(script("style={{ color: 'white' }}")).toBe(1);
    expect(script('style={{ border: "1px solid navy" }}')).toBe(1);
    expect(script('<img src="data:image/svg+xml,%23f00" />')).toBe(1);
  });

  it("flags a var() naming a primitive, an unknown token, or one computed at run time", () => {
    expect(script('style={{ color: "var(--color-blue-9)" }}')).toBe(1);
    expect(script("style={{ background: `var(--${name})` }}")).toBe(1);
    expect(script('style={{ color: "var(--color-text)" }}')).toBe(0);
  });

  it("leaves prose, identifiers and comments alone", () => {
    expect(script("const red = true;")).toBe(0);
    expect(script('<p>{"Mark the red line as done"}</p>')).toBe(0);
    expect(script("// #fff is white")).toBe(0);
  });
});

describe("the signal chokepoints", () => {
  const CHOKEPOINTS = [
    "packages/host-guard/src/signal.ts",
    "crates/bazhen-holder/src/guard.rs",
    "crates/bazhen-holder/src/linux.rs",
    "crates/bazhen-host-guard/src/lib.rs",
    "crates/bazhen-test-signal/src/lib.rs",
  ];
  const failures = (sources: Record<string, string>) =>
    signalChokepointFailures([...CHOKEPOINTS, ...Object.keys(sources)], (f) => sources[f] ?? "");

  it("names each raw signal call outside them, and where to send it instead", () => {
    expect(
      failures({
        "crates/bazhen-holder/tests/a.rs": "fn f() {}\nkill_process(pid, Signal::KILL);",
        "crates/bazhen-holder/src/b.rs": "unsafe { libc::killpg(g, 9) };",
        "scripts/c.ts": "process.kill(pid);",
      }),
    ).toEqual([expect.stringMatching(/^scripts\/c\.ts:1: .*process[.]kill.*@bazhen\/host-guard/)]);
  });
});

const line = (directive: string) => `const a = 1;\n// ${directive}\nconst b = 2;\n`;
const block = (directive: string) => `const a = 1;\n/* ${directive} */\nconst b = 2;\n`;
const inDoc = (directive: string) => `/**\n * Why.\n * ${directive}\n */\nconst b = 2;\n`;

describe("suppressionFailures", () => {
  const directives = [
    "oxlint-disable",
    "oxlint-disable-next-line bazhen/stdio-guard",
    "oxlint-disable-line no-console",
    "oxlint-enable",
    "eslint-disable",
    "eslint-disable-next-line no-console",
    "eslint-enable",
    "@ts-ignore",
    "@ts-expect-error",
    "@ts-nocheck",
    "biome-ignore lint: reason",
    "oxfmt-ignore",
    "prettier-ignore",
    "@TS-NOCHECK",
    "ESLint-Disable",
    "biome-ignore-all lint: reason",
    "biome-ignore-start lint",
  ];

  it.each(directives)("flags %s in a line comment, a block comment and a doc comment", (d) => {
    expect(suppressionFailures("a.ts", line(d))).toHaveLength(1);
    expect(suppressionFailures("a.ts", block(d))).toHaveLength(1);
    expect(suppressionFailures("a.ts", inDoc(d))).toHaveLength(1);
  });
});
