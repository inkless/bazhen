// Repository standards that no linter covers (docs/standards/code.md, testing.md). Runs first in
// `make check`; every failure names the file and the fix.

import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse as parseToml } from "smol-toml";
import { cssDeclarations } from "../apps/web/src/ui/token-sheet.ts";
import { isMain } from "./is-main.ts";
import {
  SIGNAL_CHOKEPOINTS,
  allowedSignalFailures,
  chokepointFor,
  rawSignalCalls,
} from "./signal-paths.ts";
import { STANDARDS_LISTS } from "./standards.ts";

const root = fileURLToPath(new URL("..", import.meta.url));
const failures: string[] = [];

const COVERED_ELSEWHERE = STANDARDS_LISTS.COVERED_ELSEWHERE;

/** Every file under `dir`, recursively, as repository-relative paths. */
function filesUnder(dir: string): string[] {
  if (!existsSync(join(root, dir))) return [];
  return readdirSync(join(root, dir)).flatMap((name) => {
    const rel = `${dir}/${name}`;
    return statSync(join(root, rel)).isDirectory() ? filesUnder(rel) : [rel];
  });
}

const sourceFiles = (dir: string) =>
  filesUnder(dir).filter(
    (f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f) && !f.endsWith(".d.ts"),
  );

/** Removes comments, leaving string and template literals intact. */
function stripComments(js: string): string {
  let out = "";
  let quote = "";
  for (let i = 0; i < js.length; i++) {
    const c = js[i] ?? "";
    if (quote !== "") {
      out += c;
      if (c === "\\") out += js[++i] ?? "";
      else if (c === quote) quote = "";
    } else if (c === "/" && js[i + 1] === "/") {
      while (i < js.length && js[i] !== "\n") i++;
      out += "\n";
    } else if (c === "/" && js[i + 1] === "*") {
      const end = js.indexOf("*/", i + 2);
      i = end === -1 ? js.length : end + 1;
    } else {
      if (c === '"' || c === "'" || c === "`") quote = c;
      out += c;
    }
  }
  return out;
}

/**
 * True when the TypeScript source has code that runs, not just types and re-exports.
 *
 * `stripTypeScriptTypes` warns as experimental on Node 26, so the `check` script runs this file
 * with `--disable-warning=ExperimentalWarning`. Drop that flag once this call is replaced or the
 * API is stable.
 */
export function hasRuntimeCode(source: string): boolean {
  const code = stripComments(stripTypeScriptTypes(source))
    .replace(/^\s*export\s+(\*|\{[^}]*\})\s+from\s+["'][^"']+["'];?/gm, "")
    .replace(/^\s*export\s*\{\s*\};?/gm, "");
  return code.trim().length > 0;
}

const SIBLING_TESTS = [".test.ts", ".test.tsx", ".medium.test.ts", ".medium.test.tsx"];

function checkSiblingTests(): void {
  const dirs = readdirSync(join(root, "packages"))
    .map((p) => `packages/${p}/src`)
    .concat(readdirSync(join(root, "apps")).map((a) => `apps/${a}/src`))
    .concat(["scripts"]);
  for (const file of dirs.flatMap(sourceFiles)) {
    const covering = COVERED_ELSEWHERE[file];
    if (covering !== undefined) {
      if (!existsSync(join(root, covering))) {
        failures.push(`${file}: its covering test ${covering} no longer exists.`);
      }
      continue;
    }
    if (!file.endsWith(".tsx") && !hasRuntimeCode(readFileSync(join(root, file), "utf8"))) {
      continue;
    }
    const stem = file.replace(/\.tsx?$/, "");
    if (!SIBLING_TESTS.some((ext) => existsSync(join(root, stem + ext)))) {
      failures.push(
        `${file}: has runtime code but no ${stem}.test.ts or .medium.test.ts beside it ` +
          "(docs/standards/testing.md). If another test covers it, add it to COVERED_ELSEWHERE " +
          "in standards/tests.toml.",
      );
    }
  }
  for (const file of Object.keys(COVERED_ELSEWHERE)) {
    if (!existsSync(join(root, file))) {
      failures.push(`standards/tests.toml: COVERED_ELSEWHERE lists missing ${file}.`);
    }
  }
}

// apps/web's screens use only its semantic tokens (docs/standards/ui.md); oxlint doesn't read CSS.
const PALETTE_CSS = "apps/web/src/ui/palette.css";
const TOKENS_CSS = "apps/web/src/ui/tokens.css";
const COLOUR_FUNCTION = /\b(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|color-mix|light-dark)\(/i;
const HEX_COLOUR = /(#|%23)[0-9a-f]{3,8}\b/i;
const NAMED_COLOURS = new Set(
  (
    "aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue " +
    "blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk " +
    "crimson cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki " +
    "darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen " +
    "darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue " +
    "dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite " +
    "gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo ivory khaki " +
    "lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan " +
    "lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen " +
    "lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen " +
    "magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen " +
    "mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream " +
    "mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid " +
    "palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum " +
    "powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown " +
    "seagreen seashell sienna silver skyblue slateblue slategray slategrey snow springgreen " +
    "steelblue tan teal thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen"
  ).split(" "),
);

// Forced colours (Windows High Contrast) is the one place a system colour belongs.
const SYSTEM_COLOURS = new Set(
  (
    "accentcolor accentcolortext activetext buttonborder buttonface buttontext canvas canvastext " +
    "field fieldtext graytext highlight highlighttext linktext mark marktext selecteditem " +
    "selecteditemtext visitedtext"
  ).split(" "),
);
const FORCED_COLOURS = "@media (forced-colors: active)";
const BORDER_STYLE = /\b(solid|dashed|dotted|double|groove|ridge|inset|outset)\b/;
/** The token files, and the code that reads them and draws every token from their text. */
const TOKEN_FILES = new Set([
  PALETTE_CSS,
  TOKENS_CSS,
  "apps/web/src/ui/token-sheet.ts",
  "apps/web/src/ui/swatches.tsx",
]);
/**
 * The app icon, which the browser and the OS draw as an image outside any page, where no token
 * resolves. docs/standards/ui.md, under Adding a colour, names the palette steps it holds.
 */
const ICON_FILES = new Set(["apps/web/public/icon.svg"]);

/** The custom properties a stylesheet declares, wherever it declares them. */
export function declaredTokens(css: string): Set<string> {
  return new Set(
    cssDeclarations(css)
      .filter((d) => d.property.startsWith("--"))
      .map((d) => d.property.slice(2)),
  );
}

const wordsOf = (value: string) => value.toLowerCase().split(/[^a-z-]+/);

/** A var() naming anything but a declared token, a computed name included. */
const unknownVar = (value: string, tokens: Set<string>) =>
  [...value.matchAll(/var\(\s*--([^\s,)]*)/g)].some(([, n = ""]) => !tokens.has(n));

/** Whether a CSS value sets a colour of its own rather than naming a semantic token. */
function offTokenValue(value: string, tokens: Set<string>, forcedColours: boolean): boolean {
  const w = wordsOf(value);
  return (
    HEX_COLOUR.test(value) ||
    COLOUR_FUNCTION.test(value) ||
    w.some((x) => NAMED_COLOURS.has(x)) ||
    (!forcedColours && w.some((x) => SYSTEM_COLOURS.has(x))) ||
    unknownVar(value, tokens)
  );
}

/** Whether a string literal in a script or markup is, or carries, a colour of its own. */
function offTokenLiteral(literal: string, tokens: Set<string>): boolean {
  const w = wordsOf(literal.trim());
  const colourWord = w.some((x) => NAMED_COLOURS.has(x) || SYSTEM_COLOURS.has(x));
  return (
    HEX_COLOUR.test(literal) ||
    COLOUR_FUNCTION.test(literal) ||
    unknownVar(literal, tokens) ||
    (colourWord && (w.length === 1 || BORDER_STYLE.test(literal)))
  );
}

/**
 * Lines of a file in apps/web that go around the semantic tokens: a hex colour (`%23` in a data
 * URI too), a colour function, a named colour, a system colour outside forced colours, or a
 * `var()` naming anything but one of `tokens`. CSS is read declaration by declaration; scripts and
 * markup by their string literals and attribute values, so prose and comments don't count.
 */
export function offTokenLines(
  source: string,
  kind: "css" | "script",
  tokens: Set<string>,
): { line: number; text: string }[] {
  const lines = source.split("\n");
  if (kind === "css") {
    return cssDeclarations(source)
      .filter((d) => offTokenValue(d.value, tokens, d.within.includes(FORCED_COLOURS)))
      .map((d) => ({ line: d.line, text: `${d.property}: ${d.value}` }));
  }
  return lines.flatMap((text, i) =>
    [...text.matchAll(/(["'`])((?:\\.|(?!\1)[^\\])*)\1/g)].some(([, , literal = ""]) =>
      offTokenLiteral(literal, tokens),
    )
      ? [{ line: i + 1, text: text.trim() }]
      : [],
  );
}

function checkWebTokens(): void {
  const tokens = declaredTokens(readFileSync(join(root, TOKENS_CSS), "utf8"));
  const files = filesUnder("apps/web")
    .filter((f) => !/\/(node_modules|dist|dist-types)\//.test(f))
    .filter((f) => /\.(css|tsx?|html|svg)$/.test(f) && !/\.test\.tsx?$/.test(f));
  for (const file of files) {
    if (TOKEN_FILES.has(file) || ICON_FILES.has(file)) continue;
    const source = readFileSync(join(root, file), "utf8");
    const kind = file.endsWith(".css") ? "css" : "script";
    for (const { line, text } of offTokenLines(source, kind, tokens)) {
      failures.push(
        `${file}:${line}: \`${text}\` goes around the semantic tokens; use one ${TOKENS_CSS} ` +
          "defines, adding it there (mapped onto palette.css) if none fits (docs/standards/ui.md).",
      );
    }
  }
}

/** The repository's files, tracked or not yet added, as git sees them. */
function repoFiles(): string[] {
  return execFileSync("git", ["ls-files", "-co", "--exclude-standard"], {
    cwd: root,
    encoding: "utf8",
  })
    .split("\n")
    .filter((p) => p !== "" && existsSync(join(root, p)) && statSync(join(root, p)).isFile());
}

const PRODUCT_CHOKEPOINTS = new Set(STANDARDS_LISTS.PRODUCT_CHOKEPOINTS);

/**
 * A raw signal call anywhere but a chokepoint (standards/signals.toml), each by file and line. A
 * pid there unchecked can end every process the user owns, so each signal goes through code that
 * checks its target. Rust, and the manifests that take bazhen-test-signal, are
 * crates/bazhen-standards's (signals.rs), with the lists themselves.
 */
export function signalChokepointFailures(
  files: readonly string[],
  read: (file: string) => string,
): string[] {
  const out: string[] = [];
  for (const file of files) {
    if (file.includes("node_modules/") || file.endsWith(".rs")) continue;
    // A product chokepoint is exempt: TypeScript has no test code inside one.
    const product = PRODUCT_CHOKEPOINTS.has(file);
    if (Object.hasOwn(SIGNAL_CHOKEPOINTS, file) && !product) continue;
    const text = read(file);
    out.push(...allowedSignalFailures(file, text));
    for (const { line, call, unread, unfollowed } of rawSignalCalls(file, text)) {
      if (product) continue;
      if (unfollowed === true) {
        out.push(
          `${file}:${line}: ${call}, so the check can't read the options a start there is given, ` +
            "which may set a timeout, killSignal or signal that Node enforces with a kill; call " +
            "each start by the name it's imported as, or as a member of child_process imported " +
            "with `import … from`, with its options in the call (docs/standards/testing.md).",
        );
        continue;
      }
      if (unread === true) {
        out.push(
          `${file}:${line}: ${call}, so the check can't tell whether they set a timeout, ` +
            "killSignal or signal, which Node enforces with a kill; write the args as an array " +
            "and the options as an object literal in the call, `[...args]` and `{}` included " +
            "(docs/standards/testing.md).",
        );
        continue;
      }
      out.push(
        `${file}:${line}: sends a signal directly (${call}); send it through ` +
          `${chokepointFor(file)}, which checks its target ` +
          "(docs/standards/testing.md).",
      );
    }
  }
  return out;
}

const readRepoFile = (p: string) => readFileSync(join(root, p), "utf8");

function checkSignalChokepoints(): void {
  failures.push(...signalChokepointFailures(repoFiles(), readRepoFile));
}

// A database runs each migration it hasn't recorded by name, so the names are the contract: a
// migration changed after it shipped forks the schema of every database that ran it from new ones.
const MIGRATIONS_FILE = "crates/bazhen-store/src/migrations.rs";
const MIGRATIONS_DIR = "crates/bazhen-store/src/migrations";
const MIGRATION_NAME = /^[0-9]{4}-[0-9]{2}-[0-9]{2}-[a-z0-9]+(-[a-z0-9]+)*$/;

/** What is wrong with the migrations' names in `MIGRATIONS`, given the files in their directory. */
export function migrationListFailures(
  names: readonly string[],
  files: readonly string[],
): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const name of names) {
    if (seen.has(name)) out.push(`${MIGRATIONS_FILE}: lists ${name} twice.`);
    seen.add(name);
    if (!MIGRATION_NAME.test(name)) {
      out.push(`${MIGRATIONS_FILE}: ${name} isn't named YYYY-MM-DD-slug, the day it was written.`);
    }
    if (!files.includes(`${name}.sql`)) {
      out.push(`${MIGRATIONS_FILE}: ${name} is named for no file ${MIGRATIONS_DIR}/${name}.sql.`);
    }
  }
  for (const file of files) {
    if (!seen.has(file.replace(/\.sql$/, ""))) {
      out.push(`${MIGRATIONS_DIR}/${file}: no migration in MIGRATIONS is named for it.`);
    }
  }
  return out;
}

const RUST_CHAR = /'(?:\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'/uy;
/** A literal's opening: a byte or C prefix, `r` and its hashes for a raw one, and the quote. */
const RUST_OPENING = /([bc]?)(r(#*))?(["'])/y;

/**
 * Whether `text` has an identifier just before `i`. A literal can't open there: since the 2021
 * edition `name'…'` and `name"…"` are reserved prefixes, which don't compile. A number can: `1'"'`
 * and `1u8'"'` are a number, then a char.
 */
function afterIdentifier(text: string, i: number): boolean {
  let start = i;
  while (/\w/.test(text[start - 1] ?? "")) start--;
  return start < i && !/\d/.test(text[start] ?? "");
}

/**
 * Where the Rust string or char literal starting at `i` ends, or undefined if none starts there:
 * `'…'`, `"…"` and `r#"…"#`, and each with its byte or C prefix (`b'…'`, `b"…"`, `br#"…"#`,
 * `c"…"`, `cr#"…"#`), so a quote in `b'"'` is read as the char it is. A quote after an
 * identifier opens none, as Rust allows none there, but one after a number does.
 */
function rustLiteralEnd(text: string, i: number): number | undefined {
  RUST_OPENING.lastIndex = i;
  const opening = RUST_OPENING.exec(text);
  if (opening === null || afterIdentifier(text, i)) return undefined;
  const [, prefix, raw, hashes = "", quote] = opening;
  const open = RUST_OPENING.lastIndex - 1;
  if (quote === "'") {
    if (raw !== undefined || prefix === "c") return undefined;
    RUST_CHAR.lastIndex = open;
    return RUST_CHAR.test(text) ? RUST_CHAR.lastIndex : undefined;
  }
  if (raw !== undefined) {
    const end = text.indexOf(`"${hashes}`, open + 1);
    return end < 0 ? text.length : end + 1 + hashes.length;
  }
  for (let j = open + 1; j < text.length; j++) {
    if (text[j] === "\\") j++;
    else if (text[j] === '"') return j + 1;
  }
  return text.length;
}

/**
 * `text` with each Rust comment blanked to spaces, as Rust reads them, nested block comments too,
 * and where each nested one opens. Offsets into the result are offsets into `text`.
 */
function blankRustComments(text: string): { code: string; nested: number[] } {
  let code = "";
  const nested: number[] = [];
  let i = 0;
  while (i < text.length) {
    const end = rustLiteralEnd(text, i);
    let next = i + 1;
    if (end !== undefined) {
      next = end;
    } else if (text.startsWith("//", i)) {
      next = text.indexOf("\n", i) < 0 ? text.length : text.indexOf("\n", i);
    } else if (text.startsWith("/*", i)) {
      let depth = 0;
      next = i;
      while (next < text.length) {
        if (text.startsWith("/*", next)) {
          if (depth > 0) nested.push(next);
          depth++;
          next += 2;
        } else if (text.startsWith("*/", next)) {
          depth--;
          next += 2;
          if (depth === 0) break;
        } else {
          next++;
        }
      }
    }
    const piece = text.slice(i, next);
    code += end === undefined && piece.length > 1 ? piece.replaceAll(/[^\n]/g, " ") : piece;
    i = next;
  }
  return { code, nested };
}

/** Just past the bracket that closes the one at `open` in comment-blanked `code`, or -1. */
function rustClosing(code: string, open: number): number {
  let depth = 0;
  for (let i = open; i < code.length; i++) {
    const end = rustLiteralEnd(code, i);
    if (end !== undefined) {
      i = end - 1;
    } else if ("([{".includes(code[i] ?? "")) {
      depth++;
    } else if (")]}".includes(code[i] ?? "")) {
      depth--;
      if (depth === 0) return i + 1;
    }
  }
  return -1;
}

/** Rust `code` with each literal blanked to spaces, so offsets into it are offsets into `code`. */
function blankRustLiterals(code: string): string {
  let out = "";
  for (let i = 0; i < code.length; i++) {
    const end = rustLiteralEnd(code, i);
    if (end === undefined) {
      out += code[i];
    } else {
      out += code.slice(i, end).replaceAll(/[^\n]/g, " ");
      i = end - 1;
    }
  }
  return out;
}

/** Rust `text` with its comments and literals blanked: the code Rust compiles, and only that. */
const bareRust = (text: string) => blankRustLiterals(blankRustComments(text).code);

/**
 * Where the `&[...]` that `const <name>` is set to opens and closes in comment-blanked `code`, if
 * it has one. Found where it is code, not in a literal.
 */
function rustListAt(code: string, name: string): { open: number; close: number } | undefined {
  const found = new RegExp(`\\bconst\\s+${name}\\b[^=]*=\\s*&\\[`).exec(blankRustLiterals(code));
  if (found === null) return undefined;
  const open = found.index + found[0].length - 1;
  const close = rustClosing(code, open);
  return close < 0 ? undefined : { open, close };
}

/** The items of the `&[...]` that `const <name>` is set to in `text`, comments blanked. */
function rustListItems(text: string, name: string): string[] {
  const { code } = blankRustComments(text);
  const at = rustListAt(code, name);
  if (at === undefined) return [];
  const items: string[] = [];
  let depth = 0;
  let start = at.open + 1;
  for (let i = start; i < at.close - 1; i++) {
    const end = rustLiteralEnd(code, i);
    if (end !== undefined) {
      i = end - 1;
    } else if ("([{".includes(code[i] ?? "")) {
      depth++;
    } else if (")]}".includes(code[i] ?? "")) {
      depth--;
    } else if (code[i] === "," && depth === 0) {
      items.push(code.slice(start, i));
      start = i + 1;
    }
  }
  items.push(code.slice(start, at.close - 1));
  return items.filter((item) => item.trim() !== "");
}

/**
 * Rust `code`, comments blanked, without whitespace or trailing commas, so two spellings rustfmt
 * could turn one into the other read alike. A space stays only between two word characters, or
 * a word and a quote, so `return 'x'` stays a char and not a quote after an identifier.
 */
function compactRust(code: string): string {
  let out = "";
  for (let i = 0; i < code.length; i++) {
    const end = rustLiteralEnd(code, i);
    const c = code[i] ?? "";
    if (end !== undefined) {
      out += code.slice(i, end);
      i = end - 1;
    } else if (/\s/.test(c)) {
      let j = i;
      while (/\s/.test(code[j] ?? "")) j++;
      if (/\w/.test(out.at(-1) ?? "") && /[\w'"]/.test(code[j] ?? "")) out += " ";
      i = j - 1;
    } else if (c === "," && /^\s*[)\]}]/.test(code.slice(i + 1))) {
      continue;
    } else {
      out += c;
    }
  }
  return out;
}

const RUST_LISTS = ["MIGRATIONS", "NUMBERED_MIGRATIONS"] as const;

/**
 * Why this check could read `MIGRATIONS` or `NUMBERED_MIGRATIONS` otherwise than Rust does: a
 * comment nested in another is all comment to Rust, where a reader that doesn't nest them would
 * read its end as code.
 */
export function rustListShapeFailures(text: string): string[] {
  const { code, nested } = blankRustComments(text);
  return RUST_LISTS.flatMap((name) => {
    const at = rustListAt(code, name);
    return at !== undefined && nested.some((nest) => nest >= at.open && nest < at.close)
      ? [
          `${MIGRATIONS_FILE}: ${name} has a comment nested in another; don't nest them, so ` +
            "this check reads the list as Rust does.",
        ]
      : [];
  });
}

/** The one `mod` the file may have: its tests, in a file of their own. */
const MIGRATIONS_TEST_MODULE = "#[cfg(test)]mod tests;";

/**
 * The attributes the file may have, compacted. `derive(Debug, Clone, Copy)` on `Migration`
 * derives only std's traits, so it can't compile code out or bring a name in. `cfg(test)` is
 * allowed only on the test module's line, `MIGRATIONS_TEST_MODULE`.
 */
const MIGRATIONS_ATTRIBUTES: readonly string[] = ["#[derive(Debug,Clone,Copy)]"];

/**
 * The `use`s the file may have, compacted: a std collection and rusqlite's connection, both
 * types from outside the crate, so nothing in it can rebind them.
 */
const MIGRATIONS_USES: readonly string[] = [
  "use std::collections::BTreeMap;",
  "use rusqlite::Connection;",
];

/** The macros the file may call: std's, which nothing can shadow without `macro_rules!`. */
const MIGRATIONS_MACROS: readonly string[] = ["include_str", "format"];

const RUST_KEYWORDS = new Set(
  (
    "as async await break const continue crate dyn else enum extern false fn for if impl in let " +
    "loop match mod move mut pub ref return self Self static struct super trait true type union " +
    "unsafe use where while"
  ).split(" "),
);

/** The items `bare` Rust code defines by `name`, as `fn`, `const`, a type and so on, by offset. */
const rustItemsNamed = (bare: string, name: string) => [
  ...bare.matchAll(
    new RegExp(`(?<!')\\b(fn|const|static|struct|enum|union|type|trait)\\s+${name}\\b`, "g"),
  ),
];

/** The names of the items `bare` Rust code defines. */
const rustItemNames = (bare: string) =>
  new Set(
    [
      ...bare.matchAll(
        /(?<!')\b(?:fn|const|static|struct|enum|union|type|trait)\s+(?!fn\b)([A-Za-z_]\w*)/g,
      ),
    ].map(([, name]) => name ?? ""),
  );

/**
 * Why Rust could read `MIGRATIONS_FILE` other than as this check holds it, failing closed: a
 * `macro_rules!` could rebind `include_str!` or `format!`, a `mod` with a body or a `use` could
 * bring in another `sql` or rename one, an attribute such as `#[cfg(any())]` (spaced too) could
 * compile out the definition this check reads, an `impl` or `trait` could give a value a method,
 * and a second `MIGRATIONS` could be the one that compiles. So: no `macro_rules!`, `impl`,
 * `trait` or `extern`; no `mod` but `MIGRATIONS_TEST_MODULE`; only the attributes, `use`s and
 * macros allowed above; and one definition each of the lists.
 */
export function migrationsFileFailures(text: string): string[] {
  const bare = bareRust(text);
  const compact = compactRust(bare);
  const out: string[] = [];
  const refuse = (what: string, why: string) =>
    out.push(`${MIGRATIONS_FILE}: has \`${what}\`; ${why}.`);
  const tests = compact.split(MIGRATIONS_TEST_MODULE).length - 1;
  if (tests > 1) {
    out.push(
      `${MIGRATIONS_FILE}: has ${MIGRATIONS_TEST_MODULE} ${tests} times; it may have it once.`,
    );
  }
  const rest = compact.replace(MIGRATIONS_TEST_MODULE, "");
  for (const [word] of rest.matchAll(/\b(?:macro_rules|macro|mod|impl|trait|extern)\b/g)) {
    refuse(
      word,
      "it may have no macro_rules!, impl, trait or extern, and no mod but " +
        `${MIGRATIONS_TEST_MODULE}, as each could rebind a name a shipped migration uses`,
    );
  }
  for (const [raw] of rest.matchAll(/(?<!\w)r#\w*/g)) {
    refuse(raw, "it may have no raw identifier, which this check reads as `r`");
  }
  const unread = [...new Set(bare.match(/[^\0-\x7f]/gu))];
  if (unread.length > 0) {
    refuse(
      unread.join(""),
      "its code may be ASCII only, as this check reads no other character in a name",
    );
  }
  for (const { index } of rest.matchAll(/(?<!(?<!\w)r)#/g)) {
    const open = rest.indexOf("[", index);
    const close = open < 0 || open > index + 2 ? -1 : rustClosing(rest, open);
    const attribute = rest.slice(index, close < 0 ? index + 1 : close);
    if (!MIGRATIONS_ATTRIBUTES.includes(attribute)) {
      refuse(
        attribute,
        `its only attributes may be ${MIGRATIONS_ATTRIBUTES.join(", ")} and the one on ` +
          `${MIGRATIONS_TEST_MODULE}, as another could compile out what this check reads`,
      );
    }
  }
  for (const [statement] of rest.matchAll(/\buse\b[^;]*;/g)) {
    if (!MIGRATIONS_USES.includes(statement)) {
      refuse(
        statement,
        `its only uses may be ${MIGRATIONS_USES.join(" ")} as another could bring in a name ` +
          "a shipped migration uses",
      );
    }
  }
  for (const [call, macro = ""] of rest.matchAll(/\b([A-Za-z_]\w*)!(?=[([{])/g)) {
    if (!RUST_KEYWORDS.has(macro) && !MIGRATIONS_MACROS.includes(macro)) {
      refuse(call, `the only macros it may call are ${MIGRATIONS_MACROS.join("!, ")}!`);
    }
  }
  for (const list of RUST_LISTS) {
    const count = rustItemsNamed(bare, list).length;
    if (count !== 1) {
      out.push(
        `${MIGRATIONS_FILE}: defines ${list} ${count} times; this check reads it only where ` +
          "there is one.",
      );
    }
  }
  return out;
}

/**
 * Why a method held code calls could be the crate's: another file of it may `impl` a type
 * `MIGRATIONS_FILE` defines, inherently or with a trait such as `Deref`, which this check
 * doesn't read. Every other type a held value can have is std's or rusqlite's, since the file
 * may name no other (`MIGRATIONS_USES`, `HELD_PATHS`), and the crate can't add methods to those.
 */
export function migrationImplFailures(
  text: string,
  others: readonly { path: string; text: string }[],
): string[] {
  const types = [
    ...bareRust(text).matchAll(/(?<!')\b(?:struct|enum|union|type)\s+([A-Za-z_]\w*)/g),
  ].map(([, name]) => name ?? "");
  return others.flatMap(({ path, text: other }) => {
    const bare = bareRust(other);
    return types
      .filter((type) => new RegExp(`\\bimpl\\b[^{;]*\\b${type}\\b`).test(bare))
      .map(
        (type) =>
          `${path}: implements ${type}, which ${MIGRATIONS_FILE} defines; a method held ` +
          "migration code calls could be one this check doesn't hold, so nothing may.",
      );
  });
}

/**
 * Why Rust could compile `MIGRATIONS_FILE` other than as this check reads it, from elsewhere in
 * its crate: a `macro_rules!` declared ahead of `mod migrations;` (or brought in by
 * `#[macro_use]`) shadows std's `include_str!` or `format!` inside it, `include!` compiles a file
 * this check doesn't read, and a `path` attribute, `cfg_attr` or spaced, points the module at
 * one. The crate has none.
 */
export function crateMacroFailures(files: readonly { path: string; text: string }[]): string[] {
  return files.flatMap(({ path, text }) => {
    const compact = compactRust(bareRust(text));
    const found = [...compact.matchAll(/\b(?:macro_rules|macro_use)\b|\binclude!/g)].map(
      ([word]) => word,
    );
    for (const { index } of compact.matchAll(/#!?\[/g)) {
      const open = compact.indexOf("[", index);
      const attribute = compact.slice(index, rustClosing(compact, open));
      if (/(?<![.\w])path=(?!=)/.test(attribute)) found.push(attribute);
    }
    return found.map(
      (what) =>
        `${path}: has \`${what}\`; nothing in ${MIGRATIONS_FILE}'s crate may declare or bring ` +
        "in a macro, include a file or point a module at another, as each would have Rust " +
        "compile the migrations other than as this check reads them.",
    );
  });
}

const MIGRATIONS_CRATE = "crates/bazhen-store";

/** A key a manifest's table may hold, whatever the table. */
const tomlField = (table: unknown, key: string): unknown =>
  typeof table === "object" && table !== null && !Array.isArray(table)
    ? new Map<string, unknown>(Object.entries(table)).get(key)
    : undefined;

/**
 * Why `MIGRATIONS_CRATE`'s manifest could compile a library other than `src/lib.rs`, which this
 * check reads the crate from: a `path` in `[lib]`, or in a `[[bin]]`, `[[test]]`, `[[bench]]`
 * or `[[example]]`. Read with smol-toml, as cargo reads it; a manifest it can't read fails.
 */
export function crateManifestFailures(manifest: string): string[] {
  const at = `${MIGRATIONS_CRATE}/Cargo.toml`;
  let table: unknown;
  try {
    table = parseToml(manifest);
  } catch {
    return [`${at}: isn't TOML this check can read, so it can't say where the library is.`];
  }
  const targets = [
    { name: "[lib]", target: tomlField(table, "lib") },
    ...["bin", "test", "bench", "example"].flatMap((kind) => {
      const list = tomlField(table, kind);
      return (Array.isArray(list) ? list : []).map((target) => ({ name: `[[${kind}]]`, target }));
    }),
  ];
  return targets
    .filter(({ target }) => tomlField(target, "path") !== undefined)
    .map(
      ({ name }) =>
        `${at}: ${name} sets a path; the migration check reads the crate as cargo finds it ` +
        "by default, under src/, so a target may set none.",
    );
}

/** What `migrationCrateFailures` reads the crate through: its files under a directory, and each. */
interface CrateReader {
  list: (dir: string) => string[];
  read: (path: string) => string;
}

const diskCrate: CrateReader = {
  list: filesUnder,
  read: (path) => readFileSync(join(root, path), "utf8"),
};

/**
 * What `MIGRATIONS_CRATE` holds that could have Rust compile `MIGRATIONS_FILE` (`text`) other
 * than as this check reads it: each of its sources under src/ (`crateMacroFailures`,
 * `migrationImplFailures`) and its manifest (`crateManifestFailures`).
 */
export function migrationCrateFailures(text: string, crate: CrateReader = diskCrate): string[] {
  const sources = crate
    .list(`${MIGRATIONS_CRATE}/src`)
    .filter((path) => path.endsWith(".rs"))
    .map((path) => ({ path, text: crate.read(path) }));
  return [
    ...crateMacroFailures(sources),
    ...migrationImplFailures(
      text,
      sources.filter(({ path }) => path !== MIGRATIONS_FILE),
    ),
    ...crateManifestFailures(crate.read(`${MIGRATIONS_CRATE}/Cargo.toml`)),
  ];
}

/** The names `NUMBERED_MIGRATIONS` lists in `MIGRATIONS_FILE`'s text, or none where it has none. */
export function listedNumbered(source: string): string[] {
  return rustListItems(source, "NUMBERED_MIGRATIONS").flatMap((item) =>
    [...item.matchAll(/"([^"]+)"/g)].flatMap(([, name]) => (name === undefined ? [] : [name])),
  );
}

/**
 * Whether `NUMBERED_MIGRATIONS` changed from the base's. A base before named migrations has none
 * to keep; a base with migration files whose list reads empty was misread, and fails.
 */
export function numberedHistoryFailures(
  before: readonly string[],
  now: readonly string[],
  baseHasFiles: boolean,
): string[] {
  if (before.length === 0) {
    return baseHasFiles
      ? [
          `${MIGRATIONS_FILE}: read no NUMBERED_MIGRATIONS from main's list, which has migration ` +
            "files; this check can't hold the numbered names to an unreadable list.",
        ]
      : [];
  }
  if (before.join() === now.join()) return [];
  return [
    `${MIGRATIONS_FILE}: NUMBERED_MIGRATIONS changed from main's; databases the numbering ` +
      "runner left are converted by it, so it never changes.",
  ];
}

/** `git diff --name-status` output, as each change's status and the path it ends at. */
export function parseNameStatus(text: string): { status: string; path: string }[] {
  return text
    .split("\n")
    .filter(Boolean)
    .map((line) => {
      const [status = "", path = "", renamed] = line.split("\t");
      return { status, path: renamed ?? path };
    });
}

/** The commit to hold the migrations against, as `find` gives it, or why there is none. */
export function migrationBase(find: () => string): { base: string } | { failure: string } {
  try {
    return { base: find() };
  } catch (err) {
    return {
      failure:
        `${MIGRATIONS_DIR}: no merge base with main to check shipped migrations against ` +
        `(a shallow clone needs fetch-depth: 0): ${String(err)}`,
    };
  }
}

/** The base's `MIGRATIONS_FILE`, as `show` gives it, or why it can't be read there. */
export function baseListing(show: () => string): { text: string } | { failure: string } {
  try {
    return { text: show() };
  } catch (err) {
    return {
      failure:
        `${MIGRATIONS_FILE}: can't read it at the merge base with main, so this check can't ` +
        `hold main's migrations to it: ${String(err)}`,
    };
  }
}

/** Whether the base's list was read whole: one name for each migration file the base has. */
export function baseListFailures(before: readonly string[], files: number): string[] {
  return before.length === files
    ? []
    : [
        `${MIGRATIONS_FILE}: read ${before.length} migrations from main's list, which has ` +
          `${files} files; this check can't hold main's migrations to an unreadable list.`,
      ];
}

/** One entry of `MIGRATIONS`: its name, the first string it has, and its text, compacted. */
export interface ListedMigration {
  readonly name: string | undefined;
  readonly text: string;
}

/** The two shapes an entry may take, its SQL from its file, with or without code. */
const OWN_SQL = [
  /^sql\("([^"\\]*)",include_str!\("([^"\\]*)"\)\)$/,
  /^Migration\{run:Some\([A-Za-z_]\w*\),\.\.sql\("([^"\\]*)",include_str!\("([^"\\]*)"\)\)\}$/,
];

/**
 * Which entries of `MIGRATIONS` don't take their SQL from their own file, as one with its SQL
 * written inline, included from another migration's file or overridden would: the file would be
 * unchanged, the migration not.
 */
export function migrationSourceFailures(listed: readonly ListedMigration[]): string[] {
  return listed.flatMap(({ name, text }) => {
    const own = OWN_SQL.map((shape) => shape.exec(text)).find((m) => m !== null);
    return name !== undefined && own?.[1] === name && own[2] === `migrations/${name}.sql`
      ? []
      : [
          `${MIGRATIONS_FILE}: lists ${name ?? "a migration with no name"} as ${text}; each is ` +
            'sql("<name>", include_str!("migrations/<name>.sql")), alone or in a Migration ' +
            "with run: Some(<fn>) and nothing else.",
        ];
  });
}

/** The entries `MIGRATIONS_FILE`'s text lists in `MIGRATIONS`, in order. */
export function listedMigrations(text: string): ListedMigration[] {
  return rustListItems(text, "MIGRATIONS").map((item) => {
    const compact = compactRust(item);
    return { name: migrationEntryName(compact), text: compact };
  });
}

/**
 * An entry's name: the first string `sql(` takes in Rust `code`, or failing that the first plain
 * string it has, not counting `include_str!`'s.
 */
function migrationEntryName(code: string): string | undefined {
  const strings: { value: string; before: string }[] = [];
  for (let i = 0; i < code.length; i++) {
    const end = rustLiteralEnd(code, i);
    if (end === undefined) continue;
    if (code[i] === '"') {
      strings.push({ value: code.slice(i + 1, end - 1), before: code.slice(0, i) });
    }
    i = end - 1;
  }
  const plain = strings.filter(({ before }) => !before.endsWith("include_str!("));
  return (plain.find(({ before }) => /(?<!\w)sql\($/.test(before)) ?? plain[0])?.value;
}

const namesOf = (listed: readonly ListedMigration[]) =>
  listed.flatMap(({ name }) => (name === undefined ? [] : [name]));

/**
 * Which entries the base has whose text the branch changed, as an `sql:` override or a `run`
 * added to a shipped one would. Compared compacted, so rustfmt reflowing one doesn't count.
 */
export function shippedEntryFailures(
  before: readonly ListedMigration[],
  now: readonly ListedMigration[],
): string[] {
  return before.flatMap(({ name, text }) => {
    const here = now.find((m) => m.name === name);
    return name === undefined || here === undefined || here.text === text
      ? []
      : [
          `${MIGRATIONS_FILE}: changes ${name}'s entry in MIGRATIONS from main's. A shipped ` +
            "migration has run on users' databases: add a new one.",
        ];
  });
}

/** Rust `code`, comments blanked, with each literal emptied. */
function withoutRustLiterals(code: string): string {
  let out = "";
  for (let i = 0; i < code.length; i++) {
    const end = rustLiteralEnd(code, i);
    if (end === undefined) {
      out += code[i];
    } else {
      out += '""';
      i = end - 1;
    }
  }
  return out;
}

/** The identifiers Rust `code` names on their own, not as a field, method or path's tail. */
const rustIdentifiers = (code: string) =>
  [...withoutRustLiterals(code).matchAll(/(?<![.:\w])[A-Za-z_]\w*/g)].map(([id]) => id);

/**
 * The names the `format!` strings in Rust `code` capture, as `{name}`, `{name:?}` or a `name$`
 * width or precision: names the code uses, though they're in a literal.
 */
function formatCaptures(code: string): string[] {
  const bare = blankRustLiterals(code);
  return [...bare.matchAll(/\bformat!\s*[([{]/g)].flatMap(({ index, 0: call }) => {
    let at = index + call.length;
    while (/\s/.test(code[at] ?? "")) at++;
    const end = rustLiteralEnd(code, at);
    if (end === undefined) return [];
    const inner = code.slice(at, end).replaceAll(/\{\{|\}\}/g, "");
    return [...inner.matchAll(/\{\s*([A-Za-z_]\w*)\s*[:}]|\b([A-Za-z_]\w*)\$/g)].map(
      ([, name, width]) => name ?? width ?? "",
    );
  });
}

/**
 * The source of each item Rust `text` defines by `name`, from the start of its line to the `;`
 * or brace that ends it, compacted. Found where it is code, not in a comment or literal.
 */
function rustItemSources(text: string, name: string): string[] {
  const { code } = blankRustComments(text);
  const bare = blankRustLiterals(code);
  return rustItemsNamed(bare, name).map(({ index, 1: kind }) => {
    let end = bare.length;
    let depth = 0;
    for (let i = index; i < bare.length; i++) {
      const c = bare[i] ?? "";
      if (depth === 0 && c === ";") {
        end = i + 1;
        break;
      }
      if (depth === 0 && c === "{" && kind !== "const" && kind !== "static" && kind !== "type") {
        const close = rustClosing(bare, i);
        end = close < 0 ? bare.length : close;
        break;
      }
      if ("([{".includes(c)) depth++;
      else if (")]}".includes(c)) depth--;
    }
    return compactRust(code.slice(code.lastIndexOf("\n", index) + 1, end));
  });
}

/** The calls Rust may make with no item of the file's: the prelude's variants. */
const HELD_FREE_CALLS: readonly string[] = ["Ok", "Err", "Some"];

/**
 * The paths held code may name, compacted: std's and rusqlite's, which nothing in the crate can
 * rebind. A path to anything else, `crate::`, `Self::`, `super::` or `<T as X>::` among them,
 * fails, since this check can't follow it.
 */
const HELD_PATHS: readonly string[] = [
  "String::with_capacity",
  "BTreeMap::new",
  "rusqlite::Result",
];

/**
 * Why held Rust `source` could run code this check doesn't hold, failing closed. A free call
 * must be to an item `defined` in the file (and so held in turn), to a closure the source binds
 * with `let`, or to `HELD_FREE_CALLS`; a path must be one of `HELD_PATHS`; and `self` can't
 * appear, as the file has no `impl`. A method call on a value is std's or rusqlite's: the file
 * can't define a method (no `impl` or `trait`) or bring a trait in (only `MIGRATIONS_USES`).
 */
function heldCallFailures(name: string, source: string, defined: ReadonlySet<string>): string[] {
  const code = withoutRustLiterals(source);
  const out = new Set<string>();
  const call = (callee: string, at: number) => {
    const before = code[at - 1] ?? "";
    if (before === "." || before === ":" || RUST_KEYWORDS.has(callee)) return;
    const bound = new RegExp(`\\blet (?:mut )?${callee}\\b`).test(code);
    if (!defined.has(callee) && !bound && !HELD_FREE_CALLS.includes(callee)) {
      out.add(`calls ${callee}, which isn't defined in the file`);
    }
  };
  for (const { index, 1: callee = "" } of code.matchAll(/(?<!\w)([A-Za-z_]\w*)(?:\(|::<)/g)) {
    call(callee, index);
  }
  for (const { index } of code.matchAll(/::/g)) {
    if (code[index + 2] === "<") continue;
    let start = index;
    while (/[\w:]/.test(code[start - 1] ?? "")) start--;
    let end = index + 2;
    while (/[\w:]/.test(code[end] ?? "")) end++;
    const path = code.slice(start, end);
    if (!HELD_PATHS.includes(path)) {
      out.add(`names ${path}, which isn't one of ${HELD_PATHS.join(", ")}`);
    }
  }
  if (/\b(?:self|Self)\b/.test(code)) out.add("names self");
  const named = new Set(rustIdentifiers(source));
  for (const capture of formatCaptures(source)) {
    if (!defined.has(capture) && !named.has(capture)) {
      out.add(`captures ${capture} in format!, which isn't defined in the file or bound in it`);
    }
  }
  return [...out].map(
    (why) =>
      `${MIGRATIONS_FILE}: ${name}, which a shipped migration runs, ${why}; this check can't ` +
      "hold what it would run.",
  );
}

/**
 * Which items a migration the base has uses that the branch changed: the items both lists name,
 * `sql` and each `run` among them, and each item of the file those name in turn, compared
 * compacted. An item defined other than exactly once, at the base or here, fails, as does held
 * code that calls out of what this check holds (`heldCallFailures`).
 */
export function shippedCodeFailures(baseText: string, text: string): string[] {
  const defined = new Set([...rustItemNames(bareRust(baseText)), ...rustItemNames(bareRust(text))]);
  for (const list of RUST_LISTS) defined.delete(list);
  const held = ["sql"];
  const hold = (source = "") => {
    for (const id of [...rustIdentifiers(source), ...formatCaptures(source)]) {
      if (id !== undefined && defined.has(id) && !held.includes(id)) held.push(id);
    }
  };
  for (const list of RUST_LISTS) rustItemSources(baseText, list).forEach((source) => hold(source));
  for (let i = 0; i < held.length; i++) hold(rustItemSources(baseText, held[i] ?? "")[0]);
  return held.flatMap((item) => {
    const before = rustItemSources(baseText, item);
    const now = rustItemSources(text, item);
    if (before.length !== 1 || now.length !== 1) {
      return [
        `${MIGRATIONS_FILE}: defines ${item} ${now.length} times, and main's ${before.length}, ` +
          "which a shipped migration uses; this check holds it only where each has exactly one.",
      ];
    }
    return [
      ...(before[0] === now[0]
        ? []
        : [
            `${MIGRATIONS_FILE}: changes ${item} from main's, which a shipped migration uses. A ` +
              "shipped migration has run on users' databases: add a new one.",
          ]),
      ...heldCallFailures(item, now[0] ?? "", defined),
    ];
  });
}

/** Whether `MIGRATIONS` starts with the numbered migrations, in their order. */
export function numberedFailures(names: readonly string[], numbered: readonly string[]): string[] {
  return names.slice(0, numbered.length).join() === numbered.join()
    ? []
    : [
        `${MIGRATIONS_FILE}: MIGRATIONS doesn't start with NUMBERED_MIGRATIONS in order, so a ` +
          "database from the runner that numbered them would record the wrong ones as run.",
      ];
}

/**
 * Whether the branch changed a migration that was on the base: `changed` is `git diff
 * --name-status` from the merge base over the migrations' directory, and `before` and `now` the
 * names `MIGRATIONS` lists there and here. A migration is only ever added, after the ones before.
 */
export function migrationHistoryFailures(
  changed: readonly { status: string; path: string }[],
  before: readonly string[],
  now: readonly string[],
): string[] {
  const out = changed
    .filter(({ status }) => status !== "A")
    .map(
      ({ status, path }) =>
        `${path}: ${status.startsWith("R") ? "renamed" : status === "D" ? "removed" : "edited"} ` +
        "after it was on main. A shipped migration has run on users' databases: add a new one.",
    );
  const gone = before.filter((name) => !now.includes(name));
  if (gone.length > 0) out.push(`${MIGRATIONS_FILE}: no longer lists ${gone.join(", ")}.`);
  else if (now.slice(0, before.length).join() !== before.join()) {
    out.push(
      `${MIGRATIONS_FILE}: changes the order of the migrations that were on main; ` +
        "add new ones after them.",
    );
  }
  return out;
}

const STORE_GOLDEN_WHY =
  "It is the TypeScript daemon's recorded history, frozen when the Rust daemon took over, and is " +
  "never edited: test a new migration in Rust.";

const FROZEN_HOLDER_WHY =
  "It is what that holder protocol version's peers really sent, frozen when the next version " +
  "shipped, and is never edited: change the current version's fixtures instead.";

/**
 * The holder protocol versions whose fixtures are frozen, as `FROZEN_HOLDER_FIXTURES` in
 * `HOLDER_FIXTURES_FILE` pins them by hash. The two lists must agree.
 */
export const FROZEN_HOLDER_VERSIONS = ["1.0", "1.1", "1.2", "1.3", "1.4"] as const;

const HOLDER_FIXTURES_FILE = "crates/bazhen-xtask/src/schema/fixtures.rs";

/**
 * Why a fixture the TypeScript daemon's code recorded is frozen: `script` wrote it from `of`, and
 * `reads` names the Rust tests that hold the Rust code to it.
 */
const recordedWhy = (script: string, of: string, reads: string) =>
  `It is what ${script} recorded of the TypeScript daemon's ${of}, frozen when the Rust daemon ` +
  `took over, and is never edited: ${reads} hold the Rust code to it, so test a change of ` +
  "behaviour in Rust.";

/** The folders of what the TypeScript daemon's code made of each case, and why each is frozen. */
const RECORDED_FIXTURES: readonly { path: string; why: string }[] = [
  {
    path: "packages/protocol/fixtures/core/",
    why: recordedWhy(
      "scripts/core-fixtures.ts",
      "machines, commands, mail labels and roles, in packages/core,",
      "crates/bazhen-core/tests/fixtures.rs's tests",
    ),
  },
  {
    path: "packages/protocol/fixtures/agents/",
    why: recordedWhy(
      "scripts/agent-event-fixtures.ts",
      "store",
      "crates/bazhen-store/src/agent_events_fixture.rs's tests",
    ),
  },
  {
    path: "packages/protocol/fixtures/codex/",
    why: recordedWhy(
      "scripts/codex-fixtures.ts",
      "Codex adapter",
      "crates/bazhen-harness/src/codex/tests.rs's and codex/session/tests.rs's tests",
    ),
  },
  {
    path: "packages/protocol/fixtures/details/",
    why: recordedWhy(
      "scripts/detail-fixtures.ts",
      "failure details",
      "crates/bazhen-daemon/src/failure.rs's tests",
    ),
  },
  {
    path: "packages/protocol/fixtures/config/",
    why: recordedWhy(
      "apps/daemon/src/config/fixture.ts",
      "config",
      "crates/bazhen-daemon/src/config/fixture.rs's tests",
    ),
  },
];

/**
 * Fixtures nothing writes and nothing may change, each a file or a folder ending in `/`: the
 * store's golden, what the TypeScript daemon did to real databases; what the TypeScript daemon's
 * code made of each case, as `make schema` wrote it until the Rust daemon took over; and each
 * frozen holder version's fixtures. The Rust store's, core's, harness's and daemon's tests and the
 * holder's fixture readers read them.
 */
export const FROZEN_FIXTURES: readonly { path: string; why: string }[] = [
  { path: "packages/protocol/fixtures/store/typescript.json", why: STORE_GOLDEN_WHY },
  { path: "packages/protocol/fixtures/store/events.json", why: STORE_GOLDEN_WHY },
  ...RECORDED_FIXTURES,
  ...FROZEN_HOLDER_VERSIONS.map((version) => ({
    path: `packages/protocol/fixtures/holder/${version}/`,
    why: FROZEN_HOLDER_WHY,
  })),
];

const holds = (frozen: string, path: string) =>
  frozen.endsWith("/") ? path.startsWith(frozen) : path === frozen;

/**
 * Whether the branch changed a frozen fixture: `changed` is `git diff --name-status` from the
 * merge base, and `shipped` the files under the frozen paths the base has. Any change under a
 * frozen folder fails, a file added there included, and so does any change to a frozen file. A
 * base without a frozen path fails, rather than holds nothing.
 */
export function frozenFixtureFailures(
  changed: readonly { status: string; path: string }[],
  shipped: readonly string[],
): string[] {
  const lacking = FROZEN_FIXTURES.filter(({ path }) => !shipped.some((s) => holds(path, s)));
  const missing = lacking.map(
    ({ path }) => `${path}: not at the merge base with main, so this check can't hold it there.`,
  );
  const touched = changed.flatMap(({ status, path }) => {
    const frozen = FROZEN_FIXTURES.find((entry) => holds(entry.path, path));
    if (!frozen || lacking.includes(frozen)) return [];
    const what =
      status === "A"
        ? `added under ${frozen.path}`
        : status.startsWith("R")
          ? "renamed"
          : status === "D"
            ? "removed"
            : "edited";
    return [`${path}: ${what} after it was on main. ${frozen.why}`];
  });
  return [...missing, ...touched];
}

/** Whether `FROZEN_HOLDER_FIXTURES` in `rust`, the text of `HOLDER_FIXTURES_FILE`, pins the
 * versions `FROZEN_HOLDER_VERSIONS` holds, so freezing a version in one can't skip the other. */
export function frozenHolderVersionFailures(rust: string): string[] {
  const list = /FROZEN_HOLDER_FIXTURES: &\[\(&str, &str\)\] = &\[([^;]*)\];/.exec(rust)?.[1];
  if (list === undefined) {
    return [`${HOLDER_FIXTURES_FILE}: no FROZEN_HOLDER_FIXTURES list to hold FROZEN_FIXTURES to.`];
  }
  const pinned = [...list.matchAll(/\(\s*"([^"]*)",/g)].map((m) => m[1]);
  const held: readonly string[] = FROZEN_HOLDER_VERSIONS;
  if (pinned.join() === held.join()) return [];
  return [
    `${HOLDER_FIXTURES_FILE}: FROZEN_HOLDER_FIXTURES pins ${pinned.join(", ") || "nothing"}, ` +
      `while FROZEN_HOLDER_VERSIONS in scripts/check-standards.ts holds ${held.join(", ")}. ` +
      "Freeze a version in both.",
  ];
}

const git = (...args: string[]) =>
  execFileSync("git", args, { cwd: root, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });

const GIT_LOCATION_VARS = [
  "GIT_DIR",
  "GIT_INDEX_FILE",
  "GIT_WORK_TREE",
  "GIT_PREFIX",
  "GIT_OBJECT_DIRECTORY",
  "GIT_COMMON_DIR",
];

/**
 * The commit the branch is held to: its merge base with origin/main, or with main where there is
 * no origin/main, so commits that landed there after the branch forked never count as its own.
 * git's location variables, which a hook exports, are dropped, so git reads this repository.
 */
function mergeBase(): string {
  const env = { ...process.env };
  for (const name of GIT_LOCATION_VARS) delete env[name];
  const run = (...args: string[]) =>
    execFileSync("git", args, { cwd: root, env, encoding: "utf8", stdio: "pipe" });
  let target = "main";
  try {
    run("rev-parse", "--verify", "--quiet", "origin/main^{commit}");
    target = "origin/main";
  } catch {
    // No origin/main: a clone without the remote holds the branch to main.
  }
  return run("merge-base", target, "HEAD").trim();
}

export function checkMigrations(): void {
  const files = readdirSync(join(root, MIGRATIONS_DIR)).filter((f) => f.endsWith(".sql"));
  const text = readFileSync(join(root, MIGRATIONS_FILE), "utf8");
  const listed = listedMigrations(text);
  const names = namesOf(listed);
  const numbered = listedNumbered(text);
  failures.push(...migrationsFileFailures(text));
  failures.push(...rustListShapeFailures(text));
  failures.push(...migrationCrateFailures(text));
  failures.push(...migrationListFailures(names, files));
  failures.push(...migrationSourceFailures(listed));
  failures.push(...numberedFailures(names, numbered));
  const found = migrationBase(mergeBase);
  if ("failure" in found) {
    failures.push(found.failure);
    return;
  }
  const { base } = found;
  const changed = parseNameStatus(git("diff", "--name-status", base, "--", MIGRATIONS_DIR));
  const listing = baseListing(() => git("show", `${base}:${MIGRATIONS_FILE}`));
  if ("failure" in listing) {
    failures.push(listing.failure);
    return;
  }
  const baseListed = listedMigrations(listing.text);
  const before = namesOf(baseListed);
  const shipped = git("ls-tree", "--name-only", base, `${MIGRATIONS_DIR}/`)
    .split("\n")
    .filter((path) => path.endsWith(".sql"));
  failures.push(...baseListFailures(before, shipped.length));
  failures.push(
    ...numberedHistoryFailures(listedNumbered(listing.text), numbered, shipped.length > 0),
  );
  failures.push(...migrationHistoryFailures(changed, before, names));
  failures.push(...shippedEntryFailures(baseListed, listed));
  failures.push(...shippedCodeFailures(listing.text, text));
}

const SUPPRESSION_FILES = /\.(?:[cm]?[jt]sx?|html)$/;

/**
 * What a directive looks like at the start of a comment's line. The tools differ in what they
 * obey: tsc reads `@ts-ignore` and `@ts-expect-error` on a block comment's last line and
 * `@ts-nocheck` only in a line comment, in any case; oxlint and oxfmt read the start of a comment,
 * in the case they spell. One pattern matches all of it, case-insensitive and on every line, as
 * a deliberate over-match.
 */
const DIRECTIVE =
  /^(@ts-(?:ignore|expect-error|nocheck)|(?:oxlint|eslint)-(?:disable|enable)[\w-]*|biome-ignore[\w-]*|oxfmt-ignore|prettier-ignore)/i;

const LINE_END = /\r\n?|[\n\u2028\u2029]/;
const NOT_LINE_END = "[^\\n\\r\\u2028\\u2029]*";

/**
 * Every place a comment may start, each read to its end, even one a string's slashes hide: a
 * line or block comment, an HTML comment, and a `-->`, which a script reads as a line comment
 * wherever only whitespace and comments come before it on the line.
 */
const COMMENT = new RegExp(
  "(?=(//" +
    NOT_LINE_END +
    "|/\\*[\\s\\S]*?(?:\\*/|$)|<!--[\\s\\S]*?(?:-->|$)" +
    "|-->" +
    NOT_LINE_END +
    "))",
  "g",
);

const linesIn = (text: string) => text.split(LINE_END);

/**
 * Every comment that switches a check off for the code beside it. A failing check is fixed in the
 * code, so no directive is allowed, in source, tests or a page's inline script.
 *
 * It looks for comments without parsing, so no comment can hide a directive from it, and the
 * price is that a string holding a comment's opener followed by a directive fails too: split the
 * string. Files git ignores, generated output among them, aren't scanned.
 */
export function suppressionFailures(path: string, source: string): string[] {
  const found = new Map<number, string>();
  let line = 1;
  let seen = 0;
  for (const match of source.matchAll(COMMENT)) {
    line += linesIn(source.slice(seen, match.index)).length - 1;
    seen = match.index;
    for (const [i, text] of linesIn(match[1] ?? "").entries()) {
      const directive = DIRECTIVE.exec(text.replace(/^(?:<!--|[\s/*>-])+/, ""))?.[1];
      if (directive !== undefined) found.set(line + i, directive);
    }
  }
  return [...found].map(
    ([at, directive]) =>
      `${path}:${at}: \`${directive}\` switches a check off. Fix the code the check ` +
      "reports; if the check is wrong, change the check and say why in the commit.",
  );
}

function checkSuppressions(): void {
  for (const file of repoFiles().filter((f) => SUPPRESSION_FILES.test(f))) {
    failures.push(...suppressionFailures(file, readFileSync(join(root, file), "utf8")));
  }
}

export function checkFrozenFixtures(): void {
  failures.push(
    ...frozenHolderVersionFailures(readFileSync(join(root, HOLDER_FIXTURES_FILE), "utf8")),
  );
  let base: string;
  try {
    base = mergeBase();
  } catch (err) {
    failures.push(
      "packages/protocol/fixtures/: no merge base with main to hold the frozen fixtures to " +
        `(a shallow clone needs fetch-depth: 0): ${String(err)}`,
    );
    return;
  }
  const paths = FROZEN_FIXTURES.map(({ path }) => path);
  failures.push(
    ...frozenFixtureFailures(
      parseNameStatus(git("diff", "--no-renames", "--name-status", base, "--", ...paths)),
      git("ls-tree", "-r", "--name-only", base, "--", ...paths)
        .split("\n")
        .filter(Boolean),
    ),
  );
}

/** Every check `make check` runs, in order. */
export const STANDARDS_CHECKS: readonly (() => void)[] = [
  checkSiblingTests,
  checkWebTokens,
  checkSignalChokepoints,
  checkMigrations,
  checkFrozenFixtures,
  checkSuppressions,
];

if (isMain(import.meta)) {
  for (const check of STANDARDS_CHECKS) check();

  if (failures.length > 0) {
    console.error(`Standards check failed:\n${failures.map((f) => `  - ${f}`).join("\n")}`);
    process.exit(1);
  }
}
