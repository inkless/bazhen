// Repository standards that no linter covers (docs/standards/code.md, testing.md). Runs first in
// `make check`; every failure names the file and the fix.

import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, readlinkSync, statSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse as parseToml } from "smol-toml";
import { cssDeclarations } from "../apps/web/src/ui/token-sheet.ts";
import { gateEnv } from "./rust-gate.ts";
import { COUNTED_KILLS_FLAG } from "./capped-contract.ts";
import { mergeBase } from "./falsify.ts";
import { isMain } from "./is-main.ts";
import {
  type Item,
  type Module,
  ModuleTable,
  pathBefore,
  type Resolution,
  typePaths,
  type UseBinding,
} from "./rust-modules.ts";
import {
  isIdent,
  itemEnd,
  newlinesIn,
  RUST_WHITESPACE,
  rustCode,
  testModuleFiles,
} from "./rust-source.ts";
import {
  SIGNALS_IGNORE,
  SIGNAL_CHOKEPOINTS,
  SIGNAL_CRATES,
  ALLOWED_SIGNALS,
  allowedSignalFailures,
  chokepointFor,
  chokepointReaches,
  rawSignalCalls,
} from "./signal-paths.ts";
import { STANDARDS_LISTS } from "./standards.ts";
import type { ForeignMacro } from "./standards-lists.ts";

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

// Agent context is read on every session, so it stays short, and every path and command it names
// must exist: stale context misleads every agent that reads it.
const AGENTS_MAX_LINES = 60;
const CONTEXT_DOCS = [
  "AGENTS.md",
  "docs/standards/code.md",
  "docs/standards/testing.md",
  "docs/standards/review.md",
  "docs/standards/ui.md",
  "docs/standards/rust.md",
];
const PNPM_BUILTINS = new Set(["install", "exec", "add", "remove", "update"]);
// pnpm options that take a value as the next word; every other option is a bare flag.
const PNPM_VALUE_FLAGS = new Set(["--filter", "-F", "--dir", "-C", "--reporter", "--loglevel"]);
const LINT_RULE = /^(import|vitest|typescript|unicorn|react|react-hooks|eslint|bazhen)\//;
const PATH_LIKE = /^(\.?[\w@-]+\/)+[\w.@-]*$|^\.?[\w-]+\.(ts|tsx|md|json)$/;

/** A package.json's scripts, by name, read with `read`; the root one unless `file` says. */
function packageScripts(
  read: (path: string) => string,
  file = "package.json",
): Record<string, string> {
  const pkg: unknown = JSON.parse(read(file));
  const scripts =
    typeof pkg === "object" && pkg !== null && "scripts" in pkg ? pkg.scripts : undefined;
  if (typeof scripts !== "object" || scripts === null) return {};
  return Object.fromEntries(
    Object.entries(scripts).flatMap(([k, v]) => (typeof v === "string" ? [[k, v]] : [])),
  );
}

/** The root package.json's scripts, and the Makefile's targets a person may run. */
const menu = () => ({
  scripts: new Set(Object.keys(packageScripts((p) => readFileSync(join(root, p), "utf8")))),
  targets: menuTargets(makefileTargets(readRepoFile(MAKEFILE)).targets),
});

/** The text of every inline code span, and every whitespace-separated word in fenced blocks. */
function codeSpans(text: string): string[] {
  const spans: string[] = [];
  const prose = text.replace(/^ *```[^\n]*\n([\s\S]*?)^ *```[^\n]*$/gm, (_, body: string) => {
    for (const line of body.split("\n")) spans.push(line, ...line.split(/\s+/).filter(Boolean));
    return "";
  });
  for (const [, span = ""] of prose.matchAll(/`([^`\n]+)`/g)) spans.push(span);
  return spans;
}

/** Script names run by the `pnpm ...` commands in a code span, skipping options and values. */
export function pnpmScripts(span: string): string[] {
  const scripts: string[] = [];
  for (const [, rest = ""] of span.matchAll(/\bpnpm((?: +\S+)*)/g)) {
    const words = rest.trim().split(/ +/).filter(Boolean);
    let i = 0;
    while (words[i]?.startsWith("-")) {
      const flag = words[i] ?? "";
      i += PNPM_VALUE_FLAGS.has(flag) ? 2 : 1;
    }
    if (words[i] === "run") i++;
    while (words[i]?.startsWith("-")) i++;
    const script = words[i];
    if (script !== undefined && /^[\w:-]+$/.test(script)) scripts.push(script);
  }
  return scripts;
}

// make's options that take a value as the next word; every other option is a bare word.
const MAKE_VALUE_FLAGS = new Set(["-C", "-f", "-I", "-o", "-W"]);

/**
 * The targets a span names when it is a `make` command, as a person would type it: past any
 * variables set for it, its words up to a shell operator or a word that ends a clause, less options
 * and variables. `make check tset-real.` names check and tset-real. A span whose words after `make`
 * hold one that is no option, variable or target name reads on as prose, and names the first target
 * alone: `make dev exited at start:\n${run.text}` names dev, and `make tset-real …` tset-real.
 */
export function makeTargets(span: string): string[] {
  const command = /^\s*(?:[A-Za-z_]\w*=\S*\s+)*make\b(.*)$/.exec(span);
  if (command === null) return [];
  // Up to a shell operator, or a comment, which is no part of the command.
  const [line = ""] = (command[1] ?? "").split(/&&|\|\||[;|&)]|(?:^|\s)#/);
  const words = line.match(/(?:[^\s'"]+|'[^']*'|"[^"]*")+/g) ?? [];
  const targets: string[] = [];
  for (let i = 0; i < words.length; i++) {
    const word = words[i] ?? "";
    // A word that ends a clause, as `make check.` does, ends the command too.
    const bare = word.replace(/[.,:;!?)]+$/, "");
    if (MAKE_VALUE_FLAGS.has(word)) i++;
    else if (TARGET_NAME.test(bare)) {
      targets.push(bare);
      if (bare !== word) return targets;
    } else if (!/^-|^[A-Za-z_]\w*=/.test(word)) return targets.slice(0, 1);
  }
  return targets;
}

// Files that name targets that aren't, to check they are refused.
const PLANTED_MAKE = new Set([
  "scripts/check-standards.ts",
  "scripts/check-standards.test.ts",
  // The make-names family's cases, which plant names off the menu to show them refused.
  "standards/corpus/make-names.toml",
]);
const NAMES_COMMANDS = /\.(?:md|ts|tsx|rs|sh|ya?ml|toml)$|(?:^|\/)Dockerfile$/;
const SHELL_TEXT = /\.(?:sh|ya?ml)$|(?:^|\/)Dockerfile$/;
// Where a shell line starts another command, and the words that run the one after them.
const SHELL_SEPARATOR = /&&|\|\||[;|&!({]|\$\(|\b(?:then|do|else)\b/;
const SHELL_PREFIX =
  /^\s*(?:-\s+)?(?:run:\s*|RUN(?:\s+--\S+)*\s+)?(?:(?:nohup|setsid|exec|if|time)\s+)*/;

/**
 * The text in a file that may be a command: a Markdown file's code spans and fenced lines; any
 * other file's `quoted` spans and argvs' `"make", "<target>"` (or `["<target>"`); and, in a shell script, workflow or
 * Dockerfile, each command of each line that isn't a comment.
 */
export function commandSpans(file: string, text: string): string[] {
  if (file.endsWith(".md")) return codeSpans(text);
  const spans: string[] = [];
  for (const line of text.split("\n")) {
    for (const [, span = ""] of line.matchAll(/`([^`]+)`/g)) spans.push(span);
    for (const [, target = ""] of line.matchAll(/["']make["'], +\[?["']([a-z][a-z0-9-]*)["']/g)) {
      spans.push(`make ${target}`);
    }
    if (SHELL_TEXT.test(file) && !/^\s*#/.test(line)) {
      for (const part of line.split(SHELL_SEPARATOR)) spans.push(part.replace(SHELL_PREFIX, ""));
    }
  }
  return spans;
}

/** Why a file names `make <x>` where x is no target on the menu. */
export function makeNameFailures(
  file: string,
  text: string,
  targets: ReadonlySet<string>,
): string[] {
  return [...new Set(commandSpans(file, text).flatMap(makeTargets))]
    .filter((target) => !targets.has(target))
    .map(
      (target) =>
        `${file}: names \`make ${target}\`, which is not a target on \`make help\`'s menu.`,
    );
}

/** Paths named in the code spans and fenced blocks of a Markdown document. */
export function pathCandidates(text: string): string[] {
  const paths = new Set<string>();
  for (const span of codeSpans(text)) {
    const candidate = span.replace(/:\d+$/, "");
    if (PATH_LIKE.test(candidate) && !LINT_RULE.test(candidate) && !candidate.startsWith("@")) {
      paths.add(candidate);
    }
  }
  return [...paths];
}

function checkContextFile(doc: string, { scripts }: ReturnType<typeof menu>): void {
  const text = readFileSync(join(root, doc), "utf8");
  const named = new Set(codeSpans(text).flatMap(pnpmScripts));
  for (const script of named) {
    if (!PNPM_BUILTINS.has(script) && !scripts.has(script)) {
      failures.push(`${doc}: names \`pnpm ${script}\`, which is not a package.json script.`);
    }
  }
  for (const candidate of pathCandidates(text)) {
    const local = join(root, doc, "..", candidate);
    if (!existsSync(join(root, candidate)) && !existsSync(local)) {
      failures.push(`${doc}: names \`${candidate}\`, which does not exist.`);
    }
  }
}

function checkAgentContext(): void {
  const named = menu();
  const agents = join(root, "AGENTS.md");
  if (!existsSync(agents)) {
    failures.push("AGENTS.md is missing.");
    return;
  }
  const lines = readFileSync(agents, "utf8").trimEnd().split("\n").length;
  if (lines > AGENTS_MAX_LINES) {
    failures.push(
      `AGENTS.md is ${lines} lines (budget ${AGENTS_MAX_LINES}). Keep only what an agent cannot ` +
        "discover or would otherwise get wrong; move rationale to docs/standards/.",
    );
  }
  const claude = join(root, "CLAUDE.md");
  if (!existsSync(claude) || readFileSync(claude, "utf8").trim() !== "@AGENTS.md") {
    failures.push(
      "CLAUDE.md must contain only `@AGENTS.md`: Claude Code skips AGENTS.md otherwise.",
    );
  }
  for (const doc of CONTEXT_DOCS) {
    if (existsSync(join(root, doc))) checkContextFile(doc, named);
    else failures.push(`${doc} is missing.`);
  }
}

const UNSAFE_MODULES = STANDARDS_LISTS.UNSAFE_MODULES;

/** The index just past the `]` that closes the `[` at `open`, or the end of `code`. */
function closingBracket(code: string, open: number): number {
  let depth = 0;
  for (let i = open; i < code.length; i++) {
    if (code[i] === "[") depth++;
    else if (code[i] === "]" && --depth === 0) return i + 1;
  }
  return code.length;
}

const CFG_ALLOWED = STANDARDS_LISTS.CFG_ALLOWED;

const CFG_VALUES = STANDARDS_LISTS.CFG_VALUES;

/** The predicate of a cfg or cfg_attr attribute, or undefined for any other attribute. */
function cfgPredicate(body: string): string | undefined {
  const cfg = /^cfg(_attr)?\s*\(/.exec(body);
  if (cfg === null) return undefined;
  let predicate = body.slice(cfg[0].length);
  if (cfg[1] !== undefined) {
    for (let i = 0, depth = 0; i < predicate.length; i++) {
      depth += predicate[i] === "(" ? 1 : predicate[i] === ")" ? -1 : 0;
      if (predicate[i] === "," && depth === 0) {
        predicate = predicate.slice(0, i);
        break;
      }
    }
  }
  return predicate;
}

/** The predicates of a cfg or cfg_attr attribute that aren't in CFG_ALLOWED. */
export function cfgOutsideAllowList(body: string): string[] {
  const atoms = cfgPredicate(body)?.match(/\b[A-Za-z_]\w*\b/g) ?? [];
  return [...new Set(atoms)].filter((a) => !["all", "any"].includes(a) && !(a in CFG_ALLOWED));
}

/**
 * The values a cfg or cfg_attr attribute gives a CFG_VALUES key that aren't on its list, anywhere
 * in it, a cfg nested in a cfg_attr included. `body` is the attribute as rustCode gives it, with
 * comments gone and each string `""`, and `strings` the contents of those strings, in order. A use
 * of the key that isn't `key = "value"` counts as outside the list.
 */
export function cfgValuesOutsideAllowList(body: string, strings: readonly string[]): string[] {
  if (cfgPredicate(body) === undefined) return [];
  const out: string[] = [];
  for (const [key, allowed] of Object.entries(CFG_VALUES)) {
    const uses = body.match(new RegExp(`\\b${key}\\b`, "g"))?.length ?? 0;
    const given = [...body.matchAll(new RegExp(`\\b${key}\\s*=\\s*""`, "g"))].map((m) => {
      const nth = body.slice(0, m.index + m[0].length).match(/""/g)?.length ?? 0;
      return strings[nth - 1] ?? "";
    });
    out.push(...given.filter((v) => !allowed.includes(v)).map((v) => `${key} = "${v}"`));
    if (given.length !== uses) out.push(`${key} written other than as ${key} = "..."`);
  }
  return out;
}

const UNSAFE_EXPECT = /^expect\s*\(\s*unsafe_code\s*,\s*reason\s*=\s*""\s*,?\s*\)$/;
const SEE_RUST_MD = "(docs/standards/rust.md § Lints).";

// How a test ignored as signalling processes starts: by refusing to run off a sandbox.
const REQUIRES_SANDBOX =
  /^\s*bazhen_test_signal\s*::\s*require_sandbox\s*\(\s*\)\s*(?:\.\s*unwrap\s*\(\s*\)|\?)\s*;/;

/**
 * Where the body of the first `fn` at or after `from` begins: just past its `{`, or, for a
 * function declared without one (`fn f(&self);` in a trait), just past its `;`, with no body.
 * The end of `code` if there is none.
 */
function fnBodyStart(code: string, from: number): number {
  const fn = /\bfn\s+\$?\w+/g;
  fn.lastIndex = from;
  const found = fn.exec(code);
  if (found === null) return code.length;
  let depth = 0;
  for (let i = found.index + found[0].length; i < code.length; i++) {
    const c = code[i];
    if (c === "(" || c === "[" || c === "<") depth++;
    else if (c === ")" || c === "]" || (c === ">" && code[i - 1] !== "-")) depth--;
    else if (depth <= 0 && (c === "{" || c === ";")) return i + 1;
  }
  return code.length;
}

/**
 * Why the attributes in a Rust file don't hold to the standard. Every `#` must begin an attribute
 * written out in full, so a macro can't assemble one from tokens no scan reads; no attribute may
 * allow or expect a lint, but an unsafe module's `#![expect(unsafe_code)]`; and no code may come
 * from a file the scan doesn't read (`include!`, `#[path]`).
 */
export function attributeFailures(
  file: string,
  source: string,
  unsafeModules: Record<string, string>,
): string[] {
  const strings: string[] = [];
  const code = rustCode(source, strings);
  const out: string[] = [];
  const at = (i: number) => `${file}:${code.slice(0, i).split("\n").length}`;
  for (let i = code.indexOf("#"); i !== -1; i = code.indexOf("#", i + 1)) {
    if (code[i - 1] === "r" && !isIdent(code[i - 2]) && isIdent(code[i + 1])) continue;
    const head = /^#\s*(!?)\s*\[/.exec(code.slice(i));
    if (head === null) {
      out.push(
        `${at(i)}: a \`#\` that doesn't begin an attribute, as a macro building one from tokens ` +
          `writes it. Write the attribute out in full ${SEE_RUST_MD}`,
      );
      continue;
    }
    const end = closingBracket(code, i + head[0].length - 1);
    const body = code.slice(i + head[0].length, end - 1).trim();
    const where = at(i);
    const attribute = `#${head[1]}[${body.replaceAll(/\s+/g, " ")}]`;
    const first = code.slice(0, i + head[0].length).match(/""/g)?.length ?? 0;
    const values = cfgValuesOutsideAllowList(body, strings.slice(first));
    i = end - 1;
    if (body.includes("$")) {
      out.push(
        `${where}: ${attribute} is built by a macro, so it could carry a lint suppression no check ` +
          `sees. Write the attribute out ${SEE_RUST_MD}`,
      );
    } else if (/\bpath\s*=/.test(body)) {
      out.push(
        `${where}: ${attribute} loads a module from a path the checks don't read. Put the module ` +
          "where Rust looks for it by default.",
      );
    } else if (/\b(allow|expect)\b/.test(body)) {
      const allowed = file in unsafeModules && head[1] === "!" && UNSAFE_EXPECT.test(body);
      if (!allowed) {
        out.push(
          `${where}: ${attribute} suppresses a lint. Fix the code instead; the only exceptions are ` +
            "the workspace allow-list in Cargo.toml and an unsafe module's " +
            "#![expect(unsafe_code)] (UNSAFE_MODULES in standards/crates.toml, " +
            "docs/standards/rust.md).",
        );
      }
    } else if (cfgOutsideAllowList(body).length > 0) {
      out.push(
        `${where}: ${attribute} compiles code only under ${cfgOutsideAllowList(body).join(", ")}, ` +
          "which the gates never build, so no lint or test reads it. Use a cfg in CFG_ALLOWED in " +
          `standards/crates.toml, or add one there with why ${SEE_RUST_MD}`,
      );
    } else if (values.length > 0) {
      out.push(
        `${where}: ${attribute} compiles code only under ${values.join(", ")}, which no gate ` +
          "builds. Use a value in CFG_VALUES in standards/crates.toml, or add a gate that " +
          `builds it ${SEE_RUST_MD}`,
      );
    } else if (
      head[1] === "" &&
      /^ignore\s*=\s*""$/.test(body) &&
      strings[first] === SIGNALS_IGNORE
    ) {
      // A test that signals processes it didn't start: skipped on the host, and run in a sandbox
      // by `cargo xtask gate test-all` (scripts/signal-paths.ts). It refuses to run anywhere else
      // itself, so the attribute can't serve as a plain way to switch a test off.
      if (!REQUIRES_SANDBOX.test(code.slice(fnBodyStart(code, end)))) {
        out.push(
          `${where}: a test ignored as "${SIGNALS_IGNORE}" must start with ` +
            "`bazhen_test_signal::require_sandbox().unwrap();`, so a run off a sandbox fails " +
            "instead of signalling anything (docs/standards/testing.md).",
        );
      }
    } else if (/(?:^|,)\s*(ignore|should_panic)\b/.test(body)) {
      out.push(
        `${where}: ${attribute} skips a test, or passes it when it fails. A test runs, and fails ` +
          "on what it asserts; check an error with a Result, not a panic. The one exception is " +
          `#[ignore = "${SIGNALS_IGNORE}"] (docs/standards/testing.md).`,
      );
    } else if (/\bclippy\b/.test(body)) {
      out.push(
        `${where}: ${attribute} hides code from clippy or changes how it lints. Clippy reads ` +
          `all of the code, under the workspace's lints ${SEE_RUST_MD}`,
      );
    }
  }
  for (const m of code.matchAll(/\binclude\b|\$\s*\w+\s*!/g)) {
    out.push(
      `${at(m.index)}: \`${m[0]}\` brings in code the checks don't read, or a macro the scan ` +
        "can't name. Write the code in a module of the crate.",
    );
  }
  return out;
}

const MACRO_MODULES = STANDARDS_LISTS.MACRO_MODULES;

const FOREIGN_MACROS = STANDARDS_LISTS.FOREIGN_MACROS;

/** Why a file outside MACRO_MODULES may not define a macro. */
export function macroFailures(
  file: string,
  source: string,
  macroModules: Record<string, string>,
): string[] {
  const code = rustCode(source);
  const at = (i: number) => `${file}:${code.slice(0, i).split("\n").length}`;
  return file in macroModules
    ? []
    : [...code.matchAll(/\bmacro_rules\s*!/g)].map(
        (m) =>
          `${at(m.index)}: defines a macro, inside which clippy doesn't lint, so a macro can ` +
          "hide what it would flag. Write the code out, or list the module in MACRO_MODULES in " +
          "standards/crates.toml with why (docs/standards/rust.md § Lints).",
      );
}

const FUZZED_DECODERS = STANDARDS_LISTS.FUZZED_DECODERS;
const NOT_DECODERS = STANDARDS_LISTS.NOT_DECODERS;

const PUBLIC_BYTE_FIELDS = STANDARDS_LISTS.PUBLIC_BYTE_FIELDS;

// Rust's whitespace as a regex class: `\s` has U+00A0 but not the marks U+200E and U+200F.
const SPACE = `[${[...RUST_WHITESPACE].join("")}]`;

// Where an impl item starts, its head read on by implHead. An impl block's associated types are
// its trait's, so they aren't aliases. (A trait's own associated types take no `= …` on stable, so
// the alias pattern never matches them.)
const IMPL_START = new RegExp(
  `(?<=^|[;{}])${SPACE}*(?:(?:pub(?:\\([^)]*\\))?|unsafe)${SPACE}+)*impl\\b`,
  "gm",
);

// Types a function takes that carry bytes from outside the process: anything holding u8s, a
// reader of any kind, a handle that can only be read (stdin, a child's output), or a WebSocket,
// whose `read()` takes nothing to read into, so BODY_READS can't see it. A socket, a file or an fd
// isn't one, since holding it isn't reading it: a function that reads one does so in its body,
// which BODY_READS reads.
const U8 = String.raw`(?:(?:r#)?(?:core|std)::(?:r#)?primitive::)?(?:r#)?u8`;
const BYTES_IN = new RegExp(
  String.raw`\[${U8}\b|\b(?:Vec|VecDeque)<${U8}>|\*\s*(?:const|mut)\s+${U8}\b|\bItem\s*=\s*${U8}\b|` +
    String.raw`\b(?:(?:Async)?(?:Buf)?Read(?:er)?|Buf|Bytes|BytesMut|Stdin\w*|Child(?:Stdout|Stderr)|WebSocket)\b`,
);

// The reads of std::io, the socket and fd calls, and the reads of a file, whether called as a
// method, by path or by a bare name a `use` brought in.
const READS =
  "read|read_exact|read_to_end|read_to_string|read_line|read_until|read_vectored|read_buf|" +
  "read_buf_exact|read_at|read_exact_at|recv|recv_from|recv_vectored|recvfrom|recvmsg|recvmmsg|" +
  "peek|peek_from|pread|readv|preadv";

// A read in a function's body. A method must be given something to read into, so a channel's
// `recv()`, an iterator's `peek()` and `OpenOptions::read(true)` aren't reads; stdin counts once it
// is read from or kept, not when it is only handed to `isatty` or `tcgetattr`. A call by a bare
// name is BARE_READ's.
const BODY_READS = new RegExp(
  [
    `\\.\\s*(?:${READS})\\s*\\(\\s*(?!(?:true|false)\\s*\\))[^)\\s]`,
    `::\\s*(?:${READS}|fill_buf)\\s*\\(`,
    "\\.\\s*fill_buf\\s*\\(",
    "\\bio\\s*::\\s*copy\\s*\\(",
    "\\bfrom_reader\\s*\\(",
    "\\bBufReader\\b",
    "\\bstdin\\s*\\(\\s*\\)\\s*(?:\\.\\s*(?:lock|lines|bytes)\\b|;)",
  ].join("|"),
);

// A read called by a bare name, as a `use libc::read;` or `use std::io::copy;` lets it be. A
// function of the file's own by that name is read where it is defined, so a call to it isn't one.
const BARE_READ = new RegExp(`(?<![.:]\\s*|\\bfn\\s+)\\b(${READS}|fill_buf|copy)\\s*\\(`, "g");

// A call through `self.` or `Self::` to a method named as a read. When the call is to a method the
// type's impl defines, it is read where that method is defined, as a bare name's is: one that takes
// bytes is a decoder there, and its callers through it. `Self::read` names the impl's own first.
// `self.read` does only where method lookup reaches it before a trait's: lookup tries the
// receiver's own type before borrowing it, so `self.read(&mut b)` in a `&mut self` method is
// io::Read's when the impl's own `read` takes `&self`, and in a `&self` method a trait's `&self`
// read wins over an own one taking `&mut self`. The own method wins only when it takes self as the
// caller does.
const SELF_READ = new RegExp(`\\b(self\\s*\\.|Self\\s*::)\\s*(${READS})(?=\\s*\\()`, "g");

// How a function takes self: `&mut`, `&` or by value, or none of these, as with `self: Box<Self>`
// or no self at all.
const receiver = (takes: string): "&mut" | "&" | "self" | undefined => {
  const first = /\(\s*(&\s*(?:'\w+\s+)?(mut\s+)?)?(?:mut\s+)?self\s*[,)]/.exec(takes);
  if (first === null) return undefined;
  if (first[1] === undefined) return "self";
  return first[2] === undefined ? "&" : "&mut";
};

// The names a `use … as` may not rename: each byte type above, and the containers that hold u8s.
const BYTE_TYPE_NAMES = new Set(
  (
    "u8 Read BufRead AsyncRead AsyncBufRead Reader BufReader Buf Bytes BytesMut Stdin StdinLock " +
    "ChildStdout ChildStderr WebSocket Vec VecDeque"
  ).split(" "),
);

/** The fields of a carrier that hold its bytes; `undefined` when any use of `self` may reach them. */
type Fields = Set<string> | undefined;

const unionFields = (a: Fields, b: Fields): Fields =>
  a === undefined || b === undefined ? undefined : new Set([...a, ...b]);

/** A name as a type is written: the path ending at it, `undefined` when it can't be followed. */
type Named = { name: string; path: string[] | undefined };

/** An identifier as Rust reads it: `r#type` is `type`. */
const rawless = (name: string) => name.replace(/^r#/, "");

/**
 * Each byte field, by name, of a struct carrier whose type names struct carriers only by a plain
 * path, behind at most a reference, `Box`, `Arc` or `Rc`: the carriers it may be. A use of such a
 * field may be shown not to reach their bytes (`Scope.reaches`); any other byte field's can't.
 */
type Views = Map<string, Item[]>;

/** A carrier's byte fields, and the views of those that have one. */
type Carrier = { fields: Fields; views: Views };

/**
 * What the names written in one file mean to the decoder rule. A carrier is a type holding bytes
 * from outside, by a field of a byte type or of another carrier: an enum, whose variants are read
 * by `match self`, holds them in any use of `self`, as does a struct whose bytes come by a type
 * parameter bounded by a byte trait (`struct R<T: Read>`).
 */
interface Scope {
  /** Whether a type written in `text`, at `at` in the file's code, is a carrier. */
  names(text: string, at: number): boolean;
  /** The fields holding the bytes of the type `named`, at `at`, names; `null` if not a carrier. */
  carrier(named: Named, at: number): Carrier | null;
  /**
   * Whether the use of a field, from `from` to `to` in `body`, whose view is `items` may reach
   * their bytes. It may unless it reads a field of theirs that holds none, or calls a method that
   * every one of them has inherently, whose signature can't hand bytes either way and which isn't a
   * decoder itself, where no trait may answer the call instead.
   */
  reaches(items: Item[], body: string, from: number, to: number): boolean;
  /** The byte-carrying variants of the enum `named`, at `at`, names, each with its byte fields. */
  variants(named: Named, at: number): Map<string, Fields> | undefined;
  /** The name of each enum with a byte-carrying variant. */
  enums: Set<string>;
}

const NO_CARRIERS: Scope = {
  names: () => false,
  carrier: () => null,
  reaches: () => true,
  variants: () => undefined,
  enums: new Set(),
};

/** The workspace's carriers, and by name, for a name that can't be resolved to its type. */
interface Carriers {
  fields: Map<Item, Fields>;
  variants: Map<Item, Map<string, Fields>>;
  byName: Map<string, Fields>;
  variantsByName: Map<string, Map<string, Fields>>;
  views: Map<Item, Views>;
  /** Each struct carrier's fields, by name. */
  named: Map<Item, Set<string>>;
}

/**
 * What the decoder rule reads an item's bytes from: an enum's head and its fields' types, an
 * alias's type, and an associated type's bounds and type (`type R: Read`, `type Item = Frame`).
 */
function itemTypes(item: Item, assoc: boolean): string {
  if (assoc) return item.text.replace(/^type\s+(?:r#)?\w+/, "");
  if (item.kind === "type") return /=([\s\S]*)$/.exec(item.text)?.[1] ?? "";
  if (item.kind !== "enum") return item.text.slice(item.kind.length + 1).replace(/^\s*\w+/, "");
  const variants = enumVariants(item.text);
  return variants === undefined
    ? item.text
    : [
        variants.head,
        ...variants.variants.flatMap((v) => v.fields?.map((f) => f.type) ?? v.text),
      ].join("\n");
}

const resolveNamed = (table: ModuleTable, module: Module, { name, path }: Named): Resolution =>
  path === undefined
    ? { items: [], modules: [], unresolved: new Set([name]) }
    : table.resolve(module, path);

/**
 * The carriers among the workspace's types, found by resolving each name in a type from the
 * module it is written in. A name that can't be resolved is taken for every carrier of that name,
 * so what resolution can't settle counts as it would by name alone. An associated type is one of
 * them, since only such a name reaches it: `Self::Item`, whatever impl sets it, is every `Item`.
 */
function carriersOf(table: ModuleTable): Carriers {
  const assocs = new Set(table.assocs);
  const types = [...table.items.filter((i) => i.kind !== "trait"), ...assocs];
  const named = new Map(
    types.map((item) => [
      item,
      typePaths(itemTypes(item, assocs.has(item))).map((n) => resolveNamed(table, item.module, n)),
    ]),
  );
  const found = new Set(
    types.filter((i) =>
      BYTES_IN.test(
        i.kind === "struct" || i.kind === "union" ? i.text : itemTypes(i, assocs.has(i)),
      ),
    ),
  );
  // A type holding a carrier carries bytes too, however deep: repeat until nothing is added.
  for (let grew = true; grew;) {
    grew = false;
    const names = new Set([...found].map((i) => i.name));
    for (const item of types.filter((t) => !found.has(t))) {
      const resolutions = named.get(item) ?? [];
      if (
        resolutions.some(
          (r) => r.items.some((i) => found.has(i)) || [...r.unresolved].some((n) => names.has(n)),
        )
      ) {
        found.add(item);
        grew = true;
      }
    }
  }
  const names = new Set([...found].map((i) => i.name));
  const isCarrier = (r: Resolution) =>
    r.items.some((i) => found.has(i)) || [...r.unresolved].some((n) => names.has(n));
  const holds = (type: string, module: Module) =>
    BYTES_IN.test(type) || typePaths(type).some((n) => isCarrier(resolveNamed(table, module, n)));
  const fields = new Map<Item, Fields>();
  const fieldNames = new Map<Item, Set<string>>();
  for (const item of found) {
    const struct = item.kind === "struct" ? structFields(item.text) : undefined;
    if (struct === undefined || holds(struct.head, item.module)) {
      fields.set(item, undefined);
      continue;
    }
    fields.set(
      item,
      new Set(struct.fields.filter((f) => holds(f.type, item.module)).map((f) => f.name)),
    );
    fieldNames.set(item, new Set(struct.fields.map((f) => rawless(f.name))));
  }
  const views = new Map<Item, Views>();
  for (const item of fieldNames.keys()) {
    const byField: Views = new Map();
    for (const f of structFields(item.text)?.fields ?? []) {
      const viewed = holds(f.type, item.module) ? viewOf(table, item.module, f.type) : undefined;
      if (viewed?.every((i) => fieldNames.has(i)) === true) byField.set(rawless(f.name), viewed);
    }
    views.set(item, byField);
  }
  const byName = new Map<string, Fields>();
  for (const [item, f] of fields) {
    byName.set(item.name, byName.has(item.name) ? unionFields(byName.get(item.name), f) : f);
  }
  const variants = new Map<Item, Map<string, Fields>>();
  const variantsByName = new Map<string, Map<string, Fields>>();
  for (const item of types.filter((i) => i.kind === "enum")) {
    const parsed = enumVariants(item.text);
    if (parsed === undefined) continue;
    const whole = holds(parsed.head, item.module);
    const byVariant = new Map<string, Fields>();
    for (const v of parsed.variants) {
      if (v.fields === undefined) {
        if (holds(v.text.slice(v.name.length), item.module)) byVariant.set(v.name, undefined);
        continue;
      }
      const held = v.fields
        .map((f, i) => ({ ...f, last: String(i - (v.fields?.length ?? 0)) }))
        .filter((f) => whole || holds(f.type, item.module))
        .flatMap((f) => [f.name, f.last]);
      if (held.length > 0) byVariant.set(v.name, new Set(held));
    }
    if (byVariant.size === 0) continue;
    variants.set(item, byVariant);
    variantsByName.set(item.name, mergeVariants(variantsByName.get(item.name), byVariant));
  }
  return { fields, variants, byName, variantsByName, views, named: fieldNames };
}

// A field's type that names one type by a plain path, behind at most a reference, an Arc, an Rc
// or a Box, whose methods a call on the field reaches by auto-deref, with none of the wrapper's own
// in the way. Anything else (a Mutex, an Option, a generic) answers calls with methods of its own.
const VIEWED =
  /^(?:&\s*(?:'\w+\s+)?(?:mut\s+)?)?(?:((?:(?:r#)?\w+\s*::\s*)*)(Arc|Rc|Box)\s*<\s*([^<>]*?)\s*>|([^<>]*?))$/;

const fromStdPath = (path: string[]) => /^(?:std|core|alloc)$/.test(path[0] ?? "");

/**
 * The items a field's `type`, written in `module`, names when it has VIEWED's shape and its wrapper
 * is std's: written by a std path, or brought in by a `use` of one (`Box` needs none). `undefined`
 * when it doesn't, or when a name in it can't be resolved.
 */
function viewOf(table: ModuleTable, module: Module, type: string): Item[] | undefined {
  const shape = VIEWED.exec(type.trim());
  const inner = shape?.[3] ?? shape?.[4];
  if (shape === null || inner === undefined) return undefined;
  const wrapper = shape[2];
  if (wrapper !== undefined) {
    const prefix = (shape[1] ?? "").split("::").map((p) => rawless(p.trim()));
    const bound = module.uses.get(wrapper)?.map((b) => b.value.path) ?? [];
    const fromStd =
      prefix.length > 1
        ? fromStdPath(prefix)
        : bound.length > 0
          ? bound.every(fromStdPath)
          : wrapper === "Box" && module.globs.length === 0;
    if (!fromStd) return undefined;
  }
  const path = inner.split("::").map((p) => rawless(p.trim()));
  const r = resolveNamed(table, module, { name: path.at(-1) ?? "", path });
  return r.unresolved.size === 0 && r.items.length > 0 ? r.items : undefined;
}

/**
 * Two carriers' views, as one: a field keeps its view only where every carrier holding bytes in it
 * gives it one.
 */
function mergeViews(a: Carrier, b: Carrier): Views {
  const holds = (c: Carrier, field: string) =>
    c.fields === undefined || [...c.fields].some((f) => rawless(f) === field);
  const out: Views = new Map();
  for (const field of new Set([...a.views.keys(), ...b.views.keys()])) {
    const va = a.views.get(field);
    const vb = b.views.get(field);
    if ((va === undefined && holds(a, field)) || (vb === undefined && holds(b, field))) continue;
    out.set(field, [...(va ?? []), ...(vb ?? [])]);
  }
  return out;
}

/** Two enums' byte-carrying variants, as one: either's fields may be the one a pattern binds. */
function mergeVariants(
  a: Map<string, Fields> | undefined,
  b: Map<string, Fields>,
): Map<string, Fields> {
  const out = new Map(a);
  for (const [v, f] of b) out.set(v, out.has(v) ? unionFields(out.get(v), f) : f);
  return out;
}

/** What a use of a field with a view is checked against: the same for every file. */
interface Through {
  /** Whether views are read: not on the first pass, which finds the decoders without them. */
  active: boolean;
  /** The decoders the last pass found, by key (`file::Type::fn`). */
  takers: Set<string>;
  /** Each viewed carrier's inherent methods, by name: each one's key, and whether it exposes bytes. */
  methods: Map<Item, Map<string, { key: string; exposes: boolean }[]>>;
  /** The names an impl of a trait for a type naming the item may answer; `undefined`: any. */
  traits: Map<Item, Set<string> | undefined>;
  /** The names an impl of a trait for every type may answer; `undefined`: any. */
  blanket: Set<string> | undefined;
  /** The types an attribute the scan can't read is on, which may answer any name or rewrite a field. */
  opaque: Set<Item>;
}

const unionNames = (a: Set<string> | undefined, b: Set<string> | undefined) =>
  a === undefined || b === undefined ? undefined : new Set([...a, ...b]);

// The methods a trait may answer for a carrier, or a reference, an Arc, an Rc or a Box of one, by
// an impl the scan can't read: one std writes for every type, a derive writes, or std writes for
// the wrapper. A carrier's own method of one of these names may lose the call to it.
const TRAIT_METHODS = new Set(
  (
    "as_mut as_ref borrow borrow_mut clamp clone clone_from clone_into cmp deref deref_mut drop " +
    "eq fmt ge gt hash hash_slice into le lt max min ne partial_cmp to_owned to_string try_into " +
    "type_id"
  ).split(" "),
);

// The std traits with no method outside TRAIT_METHODS, so that an impl of one answers no other
// name. An impl of any other trait from outside the workspace may answer any, and so may one of
// Deref or DerefMut: a call the type's own methods don't answer goes on to its target's.
const STD_TRAITS = new Set(
  (
    "AsMut AsRef Borrow BorrowMut Clone Copy Debug Default Display Drop Eq From Hash Ord " +
    "PartialEq PartialOrd Send Sync Unpin"
  ).split(" "),
);

// Types of std a `use` may bring in that aren't traits. Any other name from outside the workspace
// a `use` brings in may be a trait, whose methods the scan can't read.
const STD_TYPES = new Set(
  (
    "Arc AtomicBool AtomicI64 AtomicU32 AtomicU64 AtomicUsize BTreeMap BTreeSet BinaryHeap Cell " +
    "Condvar Cow Duration HashMap HashSet Instant LazyLock Mutex MutexGuard OnceCell OnceLock " +
    "Ordering OsStr OsString Path PathBuf PhantomData Pin PoisonError Rc RefCell RwLock " +
    "SystemTime VecDeque Weak"
  ).split(" "),
);

/**
 * Whether a `use` in `file`, or in a module of the workspace a glob of its brings in, may bring a
 * trait from outside the workspace into scope: by a glob, as `_`, or by a name that isn't one of
 * STD_TYPES. Its methods, which the scan can't read, may answer a call on a field. A name a module
 * of the workspace holds that isn't an item (a const, a function) is no trait; one it brings in by
 * a `use` of its own is that `use`'s.
 */
function foreignTraits(table: ModuleTable, file: string): boolean {
  const seen = new Set<UseBinding>();
  const foreignUse = (module: Module, b: UseBinding): boolean => {
    if (seen.has(b)) return false;
    seen.add(b);
    const r = table.resolve(module, b.path);
    if (r.items.length > 0 || r.modules.length > 0) {
      return b.name === "*" && r.modules.some((m) => m.bindings.some((g) => foreignUse(m, g)));
    }
    const last = rawless(b.path.at(-1) ?? "");
    const holders = b.path.length > 1 ? table.resolve(module, b.path.slice(0, -1)).modules : [];
    if (b.name !== "*" && holders.length > 0) {
      return holders.some((m) => (m.uses.get(last) ?? []).some((u) => foreignUse(m, u.value)));
    }
    return (
      b.name === "*" ||
      b.renamed?.endsWith(" as _") === true ||
      (/^[A-Z]/.test(last) && !(fromStdPath(b.path) && STD_TYPES.has(last)))
    );
  };
  return table.modulesIn(file).some((m) => m.bindings.some((b) => foreignUse(m, b)));
}

/** Whether the code at `at` in `body` is inside a macro's brackets, whose tokens it may rearrange. */
function inMacro(body: string, at: number): boolean {
  for (let open = enclosingBracket(body, at); open !== -1; open = enclosingBracket(body, open)) {
    if (/!\s*$/.test(body.slice(0, open))) return true;
  }
  return false;
}

/**
 * What the names in `file` mean, each resolved from the module it is written in, and, once
 * `through` is active, which uses of a field with a view may reach its bytes.
 */
function fileScope(table: ModuleTable, carriers: Carriers, file: string, through?: Through): Scope {
  const resolutions = (named: Named, at: number) => {
    const modules = table.modulesAt(file, at);
    return modules.length === 0
      ? [{ items: [], modules: [], unresolved: new Set([named.name]) }]
      : modules.map((m) => resolveNamed(table, m, named));
  };
  const carrier = (named: Named, at: number) => {
    let out: Carrier | null = null;
    const add = (fields: Fields, views: Views) => {
      out =
        out === null
          ? { fields, views }
          : { fields: unionFields(out.fields, fields), views: mergeViews(out, { fields, views }) };
    };
    for (const r of resolutions(named, at)) {
      for (const item of r.items) {
        if (carriers.fields.has(item)) {
          add(carriers.fields.get(item), carriers.views.get(item) ?? new Map());
        }
      }
      for (const name of r.unresolved)
        if (carriers.byName.has(name)) add(carriers.byName.get(name), new Map());
    }
    return out;
  };
  let opaque: boolean | undefined;
  const reaches = (items: Item[], body: string, from: number, to: number) => {
    if (through?.active !== true || /\buse\b/.test(body) || inMacro(body, from)) return true;
    if (items.some((i) => through.opaque.has(i))) return true;
    opaque ??= foreignTraits(table, file);
    if (opaque) return true;
    const next = new RegExp(String.raw`^\s*\.\s*(?:r#)?(\w+)(${TURBOFISH}\s*\()?`).exec(
      body.slice(to),
    );
    const name = next?.[1];
    if (name === undefined) return true;
    if (next?.[2] === undefined) {
      const held = (i: Item) =>
        [...(carriers.fields.get(i) ?? [name])].some((f) => rawless(f) === name);
      return !items.every((i) => carriers.named.get(i)?.has(name) === true && !held(i));
    }
    const { methods, traits, blanket, takers } = through;
    if (TRAIT_METHODS.has(name) || blanket === undefined || blanket.has(name)) return true;
    return !items.every((i) => {
      if (traits.has(i) && (traits.get(i)?.has(name) ?? true)) return false;
      const own = methods.get(i)?.get(name) ?? [];
      return own.length > 0 && own.every((m) => !m.exposes && !takers.has(m.key));
    });
  };
  return {
    names: (text, at) => typePaths(text).some((n) => carrier(n, at) !== null),
    carrier,
    reaches,
    variants: (named, at) => {
      let out: Map<string, Fields> | undefined;
      for (const r of resolutions(named, at)) {
        for (const item of r.items) {
          const v = carriers.variants.get(item);
          if (v !== undefined) out = mergeVariants(out, v);
        }
        for (const name of r.unresolved) {
          const v = carriers.variantsByName.get(name);
          if (v !== undefined) out = mergeVariants(out, v);
        }
      }
      return out;
    },
    enums: new Set(carriers.variantsByName.keys()),
  };
}

/**
 * A struct's fields, by name or, in a tuple struct, by index, each with whether it is `pub` to
 * other crates, and its head: its generics and `where` clause. `undefined` when the fields can't
 * be told apart. A `<` or `>` is a bracket only where a type can have one, outside any `( [ {`
 * nested in a field or the generics, since one inside may be a shift in a length (`[u8; 1 << 4]`).
 */
function structFields(
  item: string,
): { head: string; fields: { name: string; type: string; public: boolean }[] } | undefined {
  const name = /\bstruct\s+\w+\s*/.exec(item);
  const from = (name?.index ?? 0) + (name?.[0].length ?? 0);
  let i = from;
  for (let angles = 0, nested = 0; i < item.length; i++) {
    const c = item[i] ?? "";
    if (nested === 0 && angles === 0 && "{(;".includes(c)) break;
    if ("([{".includes(c)) nested++;
    else if (")]}".includes(c)) nested--;
    else if (nested === 0 && c === "<") angles++;
    else if (nested === 0 && c === ">" && item[i - 1] !== "-") angles--;
  }
  const open = item[i];
  if (open !== "{" && open !== "(") return { head: item.slice(from), fields: [] };
  const parts: string[] = [];
  let start = i + 1;
  let close = -1;
  let angles = 0;
  for (let j = i, nested = 0; j < item.length; j++) {
    const c = item[j] ?? "";
    if ("([{".includes(c)) {
      nested++;
    } else if (")]}".includes(c)) {
      nested--;
      if (nested === 0) {
        close = j;
        break;
      }
    } else if (nested === 1 && c === "<") {
      angles++;
    } else if (nested === 1 && c === ">" && item[j - 1] !== "-") {
      angles--;
    } else if (nested === 1 && angles === 0 && c === ",") {
      parts.push(item.slice(start, j));
      start = j + 1;
    }
  }
  if (close === -1 || angles !== 0) return undefined;
  parts.push(item.slice(start, close));
  const fields = parts
    .map((p) => p.replace(/#\s*\[(?:[^[\]]|\[[^\]]*\])*\]/g, "").trim())
    .filter((p) => p !== "")
    .map((p, index) => {
      const visibility = /^pub\b\s*(\([^)]*\))?\s*/.exec(p);
      const field = p.slice(visibility?.[0].length ?? 0);
      const named = /^((?:r#)?\w+)\s*:(?!:)([\s\S]*)$/.exec(field);
      return {
        name: open === "{" ? named?.[1] : String(index),
        type: open === "{" ? (named?.[2] ?? field) : field,
        public: visibility !== null && visibility[1] === undefined,
      };
    });
  if (fields.some((f) => f.name === undefined)) return undefined;
  return {
    head: item.slice(from, i) + item.slice(close + 1),
    fields: fields.map((f) => ({ ...f, name: f.name ?? "" })),
  };
}

type Variant = { name: string; text: string; fields: { name: string; type: string }[] | undefined };

/**
 * An enum's head (its generics and `where` clause) and its variants, each with its fields as a
 * struct's are read (`undefined` when they can't be told apart). `undefined` when the enum has no
 * body.
 */
function enumVariants(item: string): { head: string; variants: Variant[] } | undefined {
  const name = /\benum\s+\w+\s*/.exec(item);
  const from = (name?.index ?? 0) + (name?.[0].length ?? 0);
  let open = from;
  for (let angles = 0, nested = 0; open < item.length; open++) {
    const c = item[open] ?? "";
    if (nested === 0 && angles === 0 && c === "{") break;
    if ("([".includes(c)) nested++;
    else if (")]".includes(c)) nested--;
    else if (nested === 0 && c === "<") angles++;
    else if (nested === 0 && c === ">" && item[open - 1] !== "-") angles--;
  }
  if (item[open] !== "{") return undefined;
  const close = itemEnd(item, open) - 1;
  const parts: string[] = [];
  let start = open + 1;
  for (let i = start, nested = 0; i < close; i++) {
    const c = item[i] ?? "";
    if ("([{".includes(c)) nested++;
    else if (")]}".includes(c)) nested--;
    else if (nested === 0 && c === ",") {
      parts.push(item.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(item.slice(start, close));
  const variants = parts
    .map((p) => p.replace(/#\s*\[(?:[^[\]]|\[[^\]]*\])*\]/g, "").trim())
    .filter((p) => p !== "")
    .map((text) => {
      // Anything else before or after the name (an attribute left half stripped) and its fields
      // can't be told apart, so it fails rather than reading as a variant with none.
      const variant = /^(?:r#)?(\w+)\s*(?=$|[({=])/.exec(text);
      const rest = text.slice(variant?.[0].length ?? 0);
      const fields =
        variant === null
          ? undefined
          : /^[({]/.test(rest)
            ? structFields(`struct ${variant[1] ?? ""} ${rest}`)?.fields
            : [];
      return { name: variant?.[1] ?? /\w+/.exec(text)?.[0] ?? "", text, fields };
    });
  return { head: item.slice(from, open), variants };
}

/**
 * Whether a method body reaches the bytes of `self`, whose type holds them in `fields`
 * (`undefined`: in any use of `self`). It does by `self` itself handed on or matched, by calling a
 * method of its own that does (`calls`) or one it doesn't know, or by a use of one of those fields,
 * from `from` to `to` in `body`, that `field` says may reach them.
 */
function reachesBytes(
  body: string,
  fields: Set<string> | undefined,
  calls: (method: string) => boolean,
  field: (name: string, from: number, to: number) => boolean = () => true,
): boolean {
  if (fields === undefined) return true;
  if (/\bself\b(?!\s*(?:\.|::))/.test(body)) return true;
  const held = [...fields].map(rawless);
  if (
    held.length > 0 &&
    [...body.matchAll(new RegExp(`\\bself\\s*\\.\\s*(?:r#)?(${held.join("|")})\\b`, "g"))].some(
      (m) => field(m[1] ?? "", m.index, m.index + m[0].length),
    )
  ) {
    return true;
  }
  return [...body.matchAll(/\bself\s*\.\s*(?:r#)?(\w+)\s*(?:::\s*<[^()]*>\s*)?\(/g)].some(([, m]) =>
    calls(m ?? ""),
  );
}

/** The index of the bracket closing the `(`, `[` or `{` at `open`, or the end of `code`. */
function matchingBracket(code: string, open: number): number {
  let depth = 0;
  for (let i = open; i < code.length; i++) {
    if ("([{".includes(code[i] ?? " ")) depth++;
    else if (")]}".includes(code[i] ?? " ") && --depth === 0) return i;
  }
  return code.length;
}

/** The index of the innermost bracket open around `at`, or -1. */
function enclosingBracket(code: string, at: number): number {
  for (let i = at - 1, depth = 0; i >= 0; i--) {
    if (")]}".includes(code[i] ?? " ")) depth++;
    else if ("([{".includes(code[i] ?? " ") && depth-- === 0) return i;
  }
  return -1;
}

/**
 * The text before `at` back to the start of its arm or statement: just past the nearest `,`, `;`
 * or `}` outside brackets (an arm whose body is a block needs no comma), or the bracket open
 * around it.
 */
function headBefore(code: string, at: number): string {
  let i = at - 1;
  for (let depth = 0; i >= 0; i--) {
    const c = code[i] ?? "";
    if (depth === 0 && ",;}".includes(c)) break;
    if (")]}".includes(c)) depth++;
    else if ("([{".includes(c) && depth-- === 0) break;
  }
  return code.slice(i + 1, at);
}

/** Text ending in a value a `[` after it indexes: a name that isn't a keyword, or a bracket. */
const INDEXED =
  /(?:[)\]]|\b(?!(?:let|in|match|if|while|for|return|break|else|move|yield)\b)(?:r#)?\w+)\s*$/;

/**
 * Whether the value from `start` to `end` in `code` is (part of) a pattern: what follows it, once
 * out of the brackets around it (a tuple, a slice, `Some(…)`, a struct), is a match arm's `=>`
 * with no guard before it, an or-pattern's `|` (a closure's parameters' too), a guard's `if`
 * (`matches!`'s too), a `for`'s `in`, the `:` before a `let`'s or a parameter's type, or an `=`:
 * a `let`'s, a destructuring assignment's, or a `select!` arm's. A value built rather than matched
 * is followed by none of those: what follows the brackets around it is a `;`, the end of its
 * block, or a guard's `=>`; and one in an index is an expression, even one assigned to. A pattern
 * binding a name in `matches!` without a guard can't use it, so that needs no case.
 */
function inPattern(code: string, start: number, end: number): boolean {
  for (let from = start, to = end; ;) {
    const next = code.slice(to).trimStart();
    if (next.startsWith("=>")) return !/\bif\b/.test(headBefore(code, from));
    if (/^(?:=(?!=)|:(?!:)|\|(?!\|)|if\b|in\b)/.test(next)) return true;
    const open = enclosingBracket(code, from);
    if (open === -1 || (code[open] === "[" && INDEXED.test(code.slice(0, open)))) return false;
    from = open;
    to = matchingBracket(code, open) + 1;
  }
}

/**
 * Whether a pattern binds a name: a lowercase identifier that isn't a path, a field's name, `_` or
 * a literal. (`ref` and `mut` count, but only ever before a name that binds.)
 */
const bindsName = (pattern: string) =>
  [...pattern.matchAll(/(?<![\w.:]|::\s*)(?:r#)?[a-z_]\w*\b(?!\s*(?:::|[({!"']|:(?!:)))/g)].some(
    ([word]) => !/^(?:_|true|false)$/.test(word),
  );

/** A bracket's contents split at its top-level commas, each trimmed. */
function topLevelParts(text: string): string[] {
  const parts: string[] = [];
  let start = 0;
  for (let i = 0, depth = 0; i < text.length; i++) {
    const c = text[i] ?? "";
    if ("([{".includes(c)) depth++;
    else if (")]}".includes(c)) depth--;
    else if (depth === 0 && c === ",") {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  return [...parts, text.slice(start)].map((p) => p.trim()).filter((p) => p !== "");
}

/**
 * Whether a variant's pattern, `inner` its bracket's contents, binds a field of `fields`
 * (`undefined`: any field). A tuple variant's fields count from the front before a `..` and from
 * the back after it, as `-1` for the last.
 */
function bindsField(inner: string, named: boolean, fields: Set<string> | undefined): boolean {
  const parts = topLevelParts(inner);
  if (!named) {
    const rest = parts.indexOf("..");
    return parts.some(
      (p, i) =>
        p !== ".." &&
        bindsName(p) &&
        (fields === undefined ||
          fields.has(rest !== -1 && i > rest ? String(i - parts.length) : String(i))),
    );
  }
  return parts.some((p) => {
    const field = /^((?:r#)?\w+)\s*:(?!:)([\s\S]*)$/.exec(p);
    const name = field?.[1] ?? /(\w+)$/.exec(p)?.[1] ?? "";
    const bound = field === null ? p !== ".." : bindsName(field[2] ?? "");
    return bound && (fields === undefined || fields.has(name));
  });
}

/**
 * Where each `name @ subpattern` in `body` puts its subpattern: from just past the `@` through the
 * subpattern's path and the bracket after it (`m @ Some(…)`, `m @ (… | …)`, `m @ &Msg::Raw(…)`).
 */
function atBindings(body: string): [number, number][] {
  return [...body.matchAll(/\b(?:r#)?[a-z_]\w*\s*@/g)].map((m) => {
    const from = m.index + m[0].length;
    const lead = /^(?:\s|&|\bmut\b|\bbox\b|(?:r#)?\w+|::|<(?:[^<>]|<[^<>]*>)*>)*/.exec(
      body.slice(from),
    );
    const at = from + (lead?.[0].length ?? 0);
    return [from, "([{".includes(body[at] ?? " ") ? matchingBracket(body, at) + 1 : at];
  });
}

/** Generic arguments in a path (`::<T>`), as a pattern may give an enum or a variant. */
const TURBOFISH = String.raw`(?:\s*::\s*<(?:[^<>]|<(?:[^<>]|<[^<>]*>)*>)*>)?`;

/**
 * Whether `body`, at `offset` in its file's code, has a pattern naming a variant of an enum with
 * one carrying bytes that binds a field holding them, or binds a value holding the variant whole
 * (`r @ Reply::Data { .. }`, `r @ Some(Reply::Data { .. })`). `own`, the type an impl is for, is
 * what `Self::` names there.
 */
function bindsByteVariant(
  body: string,
  offset: number,
  scope: Scope,
  own?: { named: Named; at: number },
): boolean {
  const ownVariants = own === undefined ? undefined : scope.variants(own.named, own.at);
  const enums = [...scope.enums, ...(ownVariants === undefined ? [] : ["Self"])];
  if (enums.length === 0) return false;
  const bound = atBindings(body);
  const path = new RegExp(
    `\\b(${enums.join("|")})${TURBOFISH}\\s*::\\s*(?:r#)?(\\w+)\\b${TURBOFISH}(?!\\s*::)`,
    "g",
  );
  for (const m of body.matchAll(path)) {
    const name = m[1] ?? "";
    const byVariant =
      name === "Self"
        ? ownVariants
        : scope.variants({ name, path: pathBefore(body, m.index, name) }, offset + m.index);
    if (byVariant === undefined || !byVariant.has(m[2] ?? "")) continue;
    if (bound.some(([from, to]) => from <= m.index && m.index < to)) return true;
    const after = m.index + m[0].length;
    const open = after + (body.slice(after).length - body.slice(after).trimStart().length);
    const bracket = body[open] === "(" || body[open] === "{";
    const close = bracket ? matchingBracket(body, open) : after - 1;
    if (!inPattern(body, m.index, close + 1)) continue;
    const fields = byVariant.get(m[2] ?? "");
    if (bracket && bindsField(body.slice(open + 1, close), body[open] === "{", fields)) {
      return true;
    }
  }
  return false;
}

/**
 * Each impl block in `code`: where it spans, the type it is for, and whether its generics or
 * `where` clause bound a parameter by a byte trait (`impl<R: Read> Reader<R>`).
 */
function implBlocks(code: string): {
  start: number;
  end: number;
  head: string;
  type: string;
  named: Named;
  byteBound: boolean;
}[] {
  return implHeads(code).flatMap(({ start, open }) => {
    if (open === undefined) return [];
    const head = code.slice(start, open);
    const type = /((?:::\s*)?(?:(?:r#)?\w+\s*::\s*)*)(\w+)\s*(?:<|$)/.exec(implParts(head).type);
    const name = type?.[2] ?? "";
    const prefix = (type?.[1] ?? "")
      .split("::")
      .slice(0, -1)
      .map((p) => rawless(p.trim()));
    return [
      {
        start,
        end: itemEnd(code, open),
        head,
        type: name,
        named: { name, path: [...prefix, name] },
        byteBound: BYTES_IN.test(head),
      },
    ];
  });
}

/**
 * Each impl item in `code`: where it starts, and its body's `{`, or `undefined` where its head
 * can't be read, with where reading the head stopped. An `impl` at a line's start after anything
 * but a `;`, a brace or an attribute's `]` may be an `impl Trait` type that a long signature
 * wrapped onto its own line, or an impl in a macro's body (`=> (`, `$(`): it is an item if its
 * head can be read, and a type, passed over, if not. Reading resumes where the last head stopped,
 * so a file of heads that never end is read once.
 */
function implHeads(code: string): { start: number; open: number | undefined; end: number }[] {
  const out: { start: number; open: number | undefined; end: number }[] = [];
  const starts = new RegExp(IMPL_START.source, IMPL_START.flags);
  for (let m = starts.exec(code); m !== null; m = starts.exec(code)) {
    let before = m.index - 1;
    while (before >= 0 && RUST_WHITESPACE.has(code[before] ?? "")) before--;
    const head = implHead(code, m.index + m[0].length);
    starts.lastIndex = head.end;
    if (head.open === undefined && before >= 0 && !";{}]".includes(code[before] ?? "")) continue;
    out.push({ start: m.index, ...head });
  }
  return out;
}

/**
 * Where an impl's head that goes on from `from` ends: `open` is its body's `{`, or `undefined`
 * where it can't be read, at `end`. Brackets are matched (a `>` after `-` is an arrow's), and a
 * brace block inside them is skipped whole, so neither an array's `;` nor a const expression's
 * `>` ends the head. After an array's `;` comes its length, an expression, where `<` and `>` are
 * operators (`[u8; 8 >> 1]`). A `;` or `}` outside them, a closer that doesn't match, or the end
 * of the code can't be read.
 */
function implHead(code: string, from: number): { open: number | undefined; end: number } {
  const open: Bracket[] = [];
  for (let i = from; i < code.length; i++) {
    const c = code[i] ?? "";
    const top = open.at(-1);
    if (c === "{" && top === undefined) return { open: i, end: i };
    if (c === "{") i = closingBrace(code, i + 1) - 1;
    else if (!takeBracket(open, c, code[i - 1])) return { open: undefined, end: i };
  }
  return { open: undefined, end: code.length };
}

interface Bracket {
  closer: string;
  /** Whether it is in an array's length, where `<` and `>` are operators. */
  expression: boolean;
}

/**
 * Takes `c`, after `previous`, into the brackets `open` in a type: false where it can't be read
 * there, a closer that doesn't match or a `;` or `}` outside an array.
 */
function takeBracket(open: Bracket[], c: string, previous: string | undefined): boolean {
  const top = open.at(-1);
  const expression = top?.expression ?? false;
  const closer = { "(": ")", "[": "]", "<": expression ? undefined : ">" }[c];
  if (closer !== undefined) open.push({ closer, expression });
  else if (c === ")" || c === "]" || (c === ">" && !expression && previous !== "-")) {
    return open.pop()?.closer === c;
  } else if (c === ";" && top?.closer === "]") top.expression = true;
  else if (c === ";" || c === "}") return false;
  return true;
}

/** The line of each impl in `code` whose head can't be read. */
function unreadImplLines(code: string): number[] {
  const lines: number[] = [];
  let line = 1;
  let counted = 0;
  for (const { start, open } of implHeads(code)) {
    if (open !== undefined) continue;
    let at = start;
    while (RUST_WHITESPACE.has(code[at] ?? "")) at++;
    for (; counted < at; counted++) if (code[counted] === "\n") line++;
    lines.push(line);
  }
  return lines;
}

/** `code` with each of `spans`, in the order they start, blanked, newlines kept. */
function blankSpans(code: string, spans: { start: number; end: number }[]): string {
  let out = "";
  let at = 0;
  for (const { start, end } of spans) {
    if (end <= at) continue;
    const from = Math.max(start, at);
    out += code.slice(at, from) + newlinesIn(code.slice(from, end)).padStart(end - from);
    at = end;
  }
  return out + code.slice(at);
}

/**
 * What a field starts with, after any more attributes: `name:` in a struct or a struct literal, or
 * a shorthand `name` in a literal. An item or a statement starts otherwise.
 */
const FIELD_NEXT =
  /^(?:\s*#\s*\[[^\]]*\])*\s*(?:pub(?:\s*\([^)]*\))?\s+)?(?:r#)?\w+\s*(?::(?!:)|,|\})/;

/**
 * Where a field that starts at `start` ends: after its `,`, or before the brace that closes what
 * holds it, as the last field has no `,`. Brackets are counted, and a type's angle brackets, so
 * the `,` in `HashMap<K, V>` or `from([(0, 1)])` isn't taken for its own.
 */
function fieldEnd(code: string, start: number): number {
  let nest = 0;
  let angle = 0;
  for (let i = start; i < code.length; i++) {
    const c = code[i];
    if (c === "(" || c === "[" || c === "{") nest++;
    else if (c === ")" || c === "]" || c === "}") {
      if (nest === 0) return i;
      nest--;
    } else if (c === "<") angle++;
    else if (c === ">" && angle > 0 && code[i - 1] !== "-" && code[i - 1] !== "=") angle--;
    else if (nest === 0 && (c === ";" || (c === "," && angle === 0))) return i + 1;
  }
  return code.length;
}

const CFG_TEST = /#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/g;

/**
 * The code of a Rust file with everything under `#[cfg(test)]` blanked out, newlines kept: an
 * item to its end, and a field, of a struct or a struct literal, to its own. A field has no end
 * of its own as an item has, so `itemEnd` would run on through the next item's body.
 */
const withoutTests = (code: string) =>
  blankSpans(
    code,
    [...code.matchAll(CFG_TEST)].map((m) => {
      const after = m.index + m[0].length;
      const field = FIELD_NEXT.test(code.slice(after, after + 400));
      return { start: m.index, end: field ? fieldEnd(code, after) : itemEnd(code, after) };
    }),
  );

/**
 * Where an item's signature ends (its first `{` or `;` outside brackets), and what a function
 * takes: the signature less its return type, so its generics, parameters and `where` clause.
 * Brackets are counted, so a `;` in `[u8; 4]` or a `->` in a parameter's `fn() -> u8` isn't
 * taken for the signature's own.
 */
function signature(rest: string): { end: number; takes: string } {
  let depth = 0;
  let arrow = -1;
  let end = rest.length;
  for (let i = 0; i < rest.length; i++) {
    const c = rest[i];
    const isArrow = c === "-" && rest[i + 1] === ">";
    if (c === "(" || c === "[" || c === "<") depth++;
    else if (c === ")" || c === "]" || (c === ">" && rest[i - 1] !== "-")) depth--;
    else if (isArrow && depth <= 0 && arrow === -1) arrow = i;
    else if ((c === "{" || c === ";") && depth <= 0) {
      end = i;
      break;
    }
  }
  const whole = rest.slice(0, end);
  if (arrow === -1) return { end, takes: whole };
  const where = whole.slice(arrow).search(/\bwhere\b/);
  return { end, takes: whole.slice(0, arrow) + (where === -1 ? "" : whole.slice(arrow + where)) };
}

const inside = (i: number, spans: { start: number; end: number }[]) =>
  spans.some((s) => s.start < i && i < s.end);

/**
 * The functions in a Rust file's non-test code that take bytes: by a parameter or bound of a
 * byte type or of one of `carriers`, as a method of a carrier, through `self`, by a read in the
 * body, or by a pattern binding a byte field of one of `variants`, which is public wherever its
 * enum is. A method is named with its type (`Reader::next_frame`), so two types' methods of one
 * name stay apart.
 */
export function byteTakers(source: string, scope: Scope = NO_CARRIERS): string[] {
  const code = withoutTests(rustCode(source));
  const { blocks, fns, bodies } = rustFunctions(code);
  const carrierOf = new Map(
    blocks.map((b) => [
      b,
      b.byteBound ? { fields: undefined, views: new Map() } : scope.carrier(b.named, b.start),
    ]),
  );
  const own = new Set(
    fns
      .filter(({ m }) => !inside(m.index, blocks) && !inside(m.index, bodies))
      .map(({ m }) => m[1]),
  );
  const methods = (type: string) => fns.filter((f) => f.block?.type === type);
  const selfMethods = fns.filter(
    (f) =>
      f.block !== undefined &&
      (carrierOf.get(f.block) ?? null) !== null &&
      /\bself\b/.test(f.takes),
  );
  // A method reaching bytes through a method of its own: repeat until nothing is added.
  const viaSelf = new Set<(typeof fns)[number]>();
  for (let grew = true; grew;) {
    grew = false;
    for (const f of selfMethods.filter((s) => !viaSelf.has(s))) {
      const type = f.block?.type ?? "";
      const held = f.block === undefined ? undefined : carrierOf.get(f.block);
      const calls = (name: string) => {
        const called = methods(type).filter((g) => g.fn === name);
        return called.length === 0 || called.some((g) => viaSelf.has(g));
      };
      const field = (name: string, from: number, to: number) => {
        const items = held?.views.get(name);
        return items === undefined || scope.reaches(items, f.body, from, to);
      };
      if (reachesBytes(f.body, held?.fields, calls, field)) {
        viaSelf.add(f);
        grew = true;
      }
    }
  }
  // A call through `self` to a method of the type's own is left to that method, until the method
  // is found to be a decoder: then the call is read again, so its caller is one too.
  const nameOf = ({ fn, block }: (typeof fns)[number]) =>
    block === undefined ? fn : `${block.type}::${fn}`;
  const takersLeaving = (decoders: Set<string>) =>
    fns.flatMap((f) => {
      const { block, takes, body } = f;
      const name = nameOf(f);
      const takesSelfType =
        block !== undefined &&
        (carrierOf.get(block) ?? null) !== null &&
        /\bSelf\b/.test(takes.replace(/\bself\s*:[^,)]*/, ""));
      // The impl's own methods, not a function declared inside one's body, that aren't decoders.
      const left = fns.filter(
        (g) =>
          block !== undefined &&
          g.block === block &&
          !inside(g.m.index, bodies) &&
          !decoders.has(nameOf(g)),
      );
      const caller = receiver(takes);
      const reached = (via: string, method: string) =>
        left.some(
          (g) =>
            g.fn === method &&
            (via.startsWith("Self") || (caller !== undefined && receiver(g.takes) === caller)),
        );
      const called = body.replace(SELF_READ, (call, via: string, g: string) =>
        reached(via, g) ? call.slice(0, -g.length) + "_".repeat(g.length) : call,
      );
      const reads =
        BODY_READS.test(called) ||
        [...called.matchAll(BARE_READ)].some(([, g]) => !own.has(g)) ||
        bindsByteVariant(
          body,
          f.open,
          scope,
          block === undefined ? undefined : { named: block.named, at: block.start },
        );
      return BYTES_IN.test(takes) ||
        scope.names(takes, f.m.index) ||
        takesSelfType ||
        viaSelf.has(f) ||
        reads
        ? [name]
        : [];
    });
  for (let found = takersLeaving(new Set()); ;) {
    const next = takersLeaving(new Set(found));
    if (next.length === found.length) return next;
    found = next;
  }
}

/**
 * The impl blocks and functions of a Rust file's code, and where each function's body spans. A
 * function is in the first block around it, and named as rustc reads it (`fn r#type` is `type`).
 */
function rustFunctions(code: string) {
  const blocks = implBlocks(code);
  const fns = [...code.matchAll(/\bfn\s+(?:r#)?(\w+)/g)].map((m) => {
    const { end, takes } = signature(code.slice(m.index));
    const open = m.index + end;
    const close = code[open] === "{" ? itemEnd(code, open) : open;
    const block = blocks.find((b) => b.start < m.index && m.index < b.end);
    const sig = code.slice(m.index, open);
    return { m, fn: m[1] ?? "", block, takes, sig, open, close, body: code.slice(open, close) };
  });
  return { blocks, fns, bodies: fns.map((f) => ({ start: f.open, end: f.close })) };
}

/** Every function in a Rust file's non-test code, a method named with its type. */
function definedFunctions(source: string): string[] {
  return rustFunctions(withoutTests(rustCode(source))).fns.map(({ fn, block }) =>
    block === undefined ? fn : `${block.type}::${fn}`,
  );
}

interface ImplParts {
  params: Set<string>;
  /** Whether a type parameter carries a bound or the impl has a `where` clause. */
  bounded: boolean;
  trait: string | undefined;
  type: string;
}

/**
 * An impl's head, read for what may answer a call: the type parameters it declares, the last name
 * of the trait it implements, if any, and the type it is for, less any `where` clause.
 */
function implParts(head: string): ImplParts {
  let rest = expressionsBlanked(head.replace(/^[\s\S]*?\bimpl\b\s*/, ""));
  const params = new Set<string>();
  let bounded = false;
  if (rest.startsWith("<")) {
    let end = 0;
    for (let depth = 0; end < rest.length; end++) {
      if (rest[end] === "<") depth++;
      else if (rest[end] === ">" && rest[end - 1] !== "-" && --depth === 0) break;
    }
    for (const part of topLevelParts(rest.slice(1, end))) {
      const name = /^(?:r#)?(\w+)/.exec(part)?.[1];
      if (name !== undefined && name !== "const") params.add(name);
      bounded ||= /^(?:r#)?\w+\s*:/.test(part);
    }
    rest = rest.slice(end + 1);
  }
  let forAt = -1;
  let whereAt = rest.length;
  for (let i = 0, depth = 0; i < rest.length; i++) {
    const c = rest[i] ?? "";
    if ("<([".includes(c)) depth++;
    else if ((c === ">" && rest[i - 1] !== "-") || ")]".includes(c)) depth--;
    else if (depth === 0 && /\w/.test(c) && !/[\w#]/.test(rest[i - 1] ?? " ")) {
      const word = /^\w+/.exec(rest.slice(i))?.[0];
      if (word === "where") {
        whereAt = i;
        break;
      }
      if (word === "for" && forAt === -1 && !/^for\s*</.test(rest.slice(i))) forAt = i;
    }
  }
  const trait = forAt === -1 ? undefined : rest.slice(0, forAt).trim();
  return {
    params,
    bounded: bounded || whereAt < rest.length,
    trait:
      trait === undefined
        ? undefined
        : rawless(/((?:r#)?\w+)\s*(?:<[\s\S]*)?$/.exec(trait)?.[1] ?? ""),
    type: rest.slice(forAt === -1 ? 0 : forAt + 3, whereAt).trim(),
  };
}

/**
 * `text`, an impl's head, with each const expression in it blanked: what a brace block holds, and
 * an array's length. So a `<` or `>` in one (`{ 1 > 0 }`, `[u8; 1 << 2]`) isn't a bracket.
 */
function expressionsBlanked(text: string): string {
  let out = "";
  const open: Bracket[] = [];
  for (let i = 0, braces = 0; i < text.length; i++) {
    const c = text[i] ?? "";
    if (braces === 0 && c !== "{") takeBracket(open, c, text[i - 1]);
    if (c === "}" && braces > 0) braces--;
    out += braces > 0 || (open.at(-1)?.expression ?? false) ? " " : c;
    if (c === "{") braces++;
  }
  return out;
}

// A trait impl's type that is one of its own parameters, behind at most a reference or a std
// pointer, so that it is implemented for every type, a carrier and its Arc among them.
const BLANKET =
  /^(?:&\s*(?:'\w+\s+)?(?:mut\s+)?)?(?:(?:(?:::\s*)?(?:(?:r#)?\w+\s*::\s*)+)?(?:r#)?(?:Arc|Rc|Box|Pin)\s*<\s*(?:r#)?(\w+)\s*>|(?:r#)?(\w+))$/;

/**
 * Whether a method's signature `sig`, at `at` in its file, may hand bytes to its caller or take
 * them: it names a byte type, a carrier, a type alias that `alias` says does, `u8`, `Self`, an
 * `impl` or `dyn` type, a qualified path (`<T as Trait>::Out`), or a type parameter of its own.
 */
function exposes(sig: string, at: number, scope: Scope, alias: (n: Named) => boolean): boolean {
  return (
    BYTES_IN.test(sig) ||
    /\b(?:u8|Self|dyn|impl|as|where)\b/.test(sig) ||
    /^fn\s+(?:r#)?\w+\s*<\s*(?:'\w+\s*(?::[^,>]*)?,\s*)*(?!')[^\s>]/.test(sig) ||
    scope.names(sig, at) ||
    typePaths(sig).some(alias)
  );
}

// An attribute that may leave out what it is on: `#[cfg(…)]`, or a `cfg_attr`, which may add one.
const CFG_ATTRIBUTE = /#\s*\[\s*cfg(?:_attr)?\s*\(/;

// What may come between a function's attributes and its `fn`.
const FN_QUALIFIERS =
  /(?:(?:pub(?:\s*\([^)]*\))?|async|const|unsafe|default|extern(?:\s*"[^"]*")?)\s+)*$/;

/** The attributes written right before `at` in `code`, outer ones first. */
function attributesBefore(code: string, at: number): string {
  let start = at;
  for (;;) {
    let close = start;
    while (close > 0 && /\s/.test(code[close - 1] ?? "")) close--;
    if (code[close - 1] !== "]") break;
    let open = close - 1;
    for (let depth = 0; open >= 0; open--) {
      if (code[open] === "]") depth++;
      else if (code[open] === "[" && --depth === 0) break;
    }
    let hash = open - 1;
    while (hash >= 0 && /\s/.test(code[hash] ?? "")) hash--;
    if (code[hash] !== "#") break;
    start = hash;
  }
  return code.slice(start, at);
}

/** Whether a module, or one it is in, may be left out by a `cfg`. */
function cfgModule(module: Module | undefined): boolean {
  const parent = module?.parent;
  if (module === undefined || parent === undefined) return false;
  const declared = [...parent.children.values()].flat().filter((b) => b.value === module);
  return declared.some((b) => b.conditional) || cfgModule(parent);
}

/**
 * Whether an inherent impl's methods are a type's under every build and for every one of its
 * instances: no `cfg` may leave the impl or its module out, each type argument of its type is one
 * of the impl's own parameters (`impl Runtime<Fast>` is not every `Runtime`'s), and none of those
 * carries a bound (`impl<O: Output> Holder<O>` is only the `Holder`s whose `O` meets it), which
 * the scan can't tell of a field's type.
 */
function everyInstance(code: string, at: number, modules: Module[], parts: ImplParts): boolean {
  if (CFG_ATTRIBUTE.test(attributesBefore(code, at)) || modules.some(cfgModule)) return false;
  if (parts.bounded) return false;
  const args = /<([\s\S]*)>\s*$/.exec(parts.type)?.[1];
  return args === undefined || topLevelParts(args).every((a) => parts.params.has(a.trim()));
}

/** Whether a `cfg` may leave out the function whose `fn` is at `at` in `code`. */
function cfgFunction(code: string, at: number): boolean {
  const before = code.slice(Math.max(0, at - 200), at);
  const qualifiers = FN_QUALIFIERS.exec(before)?.[0].length ?? 0;
  return CFG_ATTRIBUTE.test(attributesBefore(code, at - qualifiers));
}

// The macros of std, none of which writes an impl. `include!` isn't one: it brings in code the scan
// doesn't read.
const STD_MACROS = new Set(
  (
    "addr_of addr_of_mut assert assert_eq assert_ne cfg column compile_error concat dbg " +
    "debug_assert debug_assert_eq debug_assert_ne env eprint eprintln file format format_args " +
    "include_bytes include_str line matches module_path option_env panic pin print println " +
    "stringify thread_local todo unimplemented unreachable vec write writeln"
  ).split(" "),
);

// The macros of STD_MACROS a file names only by a path or a `use`: the rest are in its prelude.
const UNPRELUDED_MACROS = new Set(["addr_of", "addr_of_mut", "pin"]);

// The attributes the compiler reads itself, which write no item.
const BUILTIN_ATTRIBUTES = new Set(
  (
    "allow cfg cold deny deprecated doc expect forbid ignore inline must_use non_exhaustive repr " +
    "should_panic test track_caller warn"
  ).split(" "),
);

// The derives of std. Each writes an impl, for the type derived only, of a trait whose methods are
// all in TRAIT_METHODS.
const STD_DERIVES = new Set("Clone Copy Debug Default Eq Hash Ord PartialEq PartialOrd".split(" "));

// The helper attributes of the derives the workspace uses (serde's, thiserror's, Default's,
// schemars'), which the derive reads and the compiler drops.
const DERIVE_HELPERS = new Set("backtrace default error from schemars serde source".split(" "));

// The `!` of a macro call, its path read back from it, so a long run of names is read once.
const MACRO_BANG = /!\s*[({[]/g;

// Words that may come right before a `!` that negates, as `if !(x)` does.
const KEYWORDS = new Set(
  "as break else if in let loop match move mut return unsafe where while yield".split(" "),
);

/** Every list's names, or `undefined` when any one is. */
const allOf = (lists: (string[] | undefined)[]) =>
  lists.some((l) => l === undefined) ? undefined : lists.flatMap((l) => l ?? []);

/**
 * Where a macro or attribute written as `path` in `module` comes from, as each path outside the
 * workspace it may name (`std::format`, `tracing::warn`) or `prelude::<name>` for a bare name no
 * `use` binds where `prelude` allows one. `undefined` when it may be the workspace's own, or the
 * scan can't tell: a glob in a module on the way may bring the name in, a `use` binds a crate's
 * name to another path, or a re-export goes round.
 */
function macroOrigins(
  table: ModuleTable,
  module: Module,
  path: string[],
  prelude: boolean,
  depth = 0,
): string[] | undefined {
  const segments = path.map(rawless);
  const [first = "", ...rest] = segments;
  const last = rest.at(-1) ?? first;
  const follow = (m: Module, p: string[], bare: boolean) =>
    depth > 16 ? undefined : macroOrigins(table, m, p, bare, depth + 1);
  if (rest.length === 0) {
    if (module.globs.length > 0) return undefined;
    const uses = module.uses.get(first) ?? [];
    if (uses.length === 0) return prelude ? [`prelude::${first}`] : undefined;
    return allOf(uses.map((u) => follow(module, u.value.path, false)));
  }
  if (!["crate", "self", "super"].includes(first)) {
    if (module.globs.length > 0) return undefined;
    const uses = module.uses.get(first) ?? [];
    if (uses.some((u) => u.value.path.filter((p) => p !== "").join("::") !== first)) {
      return undefined;
    }
  }
  const holder = table.resolve(module, segments.slice(0, -1));
  if (holder.items.length > 0 || holder.unresolved.size > 0) return undefined;
  if (holder.modules.length === 0) return [segments.filter((p) => p !== "").join("::")];
  return allOf(holder.modules.map((m) => follow(m, [last], false)));
}

/** Whether every module at `at` in `file` takes `path` to a name `known` accepts. */
function knownIn(
  table: ModuleTable,
  file: string,
  at: number,
  path: string[],
  known: (origin: string) => boolean,
): boolean {
  return table
    .modulesAt(file, at)
    .every((m) => macroOrigins(table, m, path, true)?.every(known) === true);
}

/** Each attribute written in `text`, outer or inner, as the path it names and its arguments. */
function attributesIn(text: string): { path: string[]; args: string; at: number }[] {
  const out: { path: string[]; args: string; at: number }[] = [];
  for (const m of text.matchAll(/#\s*!?\s*\[/g)) {
    const open = m.index + m[0].length - 1;
    out.push({ ...attributeParts(text.slice(open + 1, matchingBracket(text, open))), at: m.index });
  }
  return out;
}

/** An attribute's body, `path(args)` or `path = value`, split; a path it can't read is `[]`. */
function attributeParts(body: string): { path: string[]; args: string } {
  const head = /^\s*((?:r#)?\w+(?:\s*::\s*(?:r#)?\w+)*)\s*/.exec(body);
  if (head === null) return { path: [], args: "" };
  const path = (head[1] ?? "").split("::").map((p) => rawless(p.trim()));
  const rest = body.slice(head[0].length);
  return { path, args: rest.startsWith("(") ? rest.slice(1, rest.lastIndexOf(")")) : "" };
}

/**
 * Whether an attribute `path(args)`, in a module at `at` in `file`, is one `name` accepts: it is
 * the compiler's own, or a `cfg_attr` adding only such, read by a name no `use` rebinds.
 */
function knownAttribute(
  table: ModuleTable,
  file: string,
  at: number,
  attribute: { path: string[]; args: string },
  name: (n: string, args: string) => boolean,
): boolean {
  const { path, args } = attribute;
  if (path.length === 0) return false;
  if (path.length === 1 && path[0] === "cfg_attr") {
    return topLevelParts(args)
      .slice(1)
      .every((a) => knownAttribute(table, file, at, attributeParts(a), name));
  }
  return knownIn(
    table,
    file,
    at,
    path,
    (o) => o.startsWith("prelude::") && name(o.slice("prelude::".length), args),
  );
}

/** Whether a derive by `path` is one of std's, in a module at `at` in `file`. */
function stdDerive(table: ModuleTable, file: string, at: number, path: string[]): boolean {
  return knownIn(table, file, at, path, (o) => {
    const [from = "", ...rest] = o.split("::");
    return STD_DERIVES.has(rest.at(-1) ?? "") && /^(?:prelude|std|core)$/.test(from);
  });
}

/**
 * Whether `code`, the code of `file`, may write an impl the scan can't read, for a type it can't
 * tell: by a macro, anywhere, that is neither std's nor one of `trusted`, or by an attribute,
 * anywhere, that is neither the compiler's own nor a helper of a derive. A macro's expansion may
 * hold a block, and an impl in a block holds for the whole crate. A call of one of the
 * workspace's own macros, `rules`, is never known, since its body may assemble an impl from the
 * tokens it is handed. Each path a macro of another crate is called by goes into `called`.
 */
function unreadImpls(
  table: ModuleTable,
  file: string,
  code: string,
  trusted: Set<string>,
  rules: Set<string>,
  called: Set<string>,
): boolean {
  let unread = false;
  const known = (origin: string) => {
    const [from = "", ...rest] = origin.split("::");
    const name = rest.at(-1) ?? "";
    if (from === "prelude") {
      return STD_MACROS.has(name) && !UNPRELUDED_MACROS.has(name) && !rules.has(name);
    }
    if (/^(?:std|core|alloc)$/.test(from)) return STD_MACROS.has(name);
    called.add(origin);
    return trusted.has(origin);
  };
  for (const m of code.matchAll(MACRO_BANG)) {
    let end = m.index;
    while (end > 0 && /\s/.test(code[end - 1] ?? "")) end--;
    let start = end;
    while (start > 0 && /\w/.test(code[start - 1] ?? "")) start--;
    const name = code.slice(start, end);
    if (name === "") continue;
    const raw = code.slice(start - 2, start) === "r#";
    if (!raw && KEYWORDS.has(name)) continue;
    const path = pathBefore(code, raw ? start - 2 : start, name);
    if (path === undefined || !knownIn(table, file, m.index, path, known)) unread = true;
  }
  for (const attribute of attributesIn(code)) {
    const ok = knownAttribute(
      table,
      file,
      attribute.at,
      attribute,
      (n) => BUILTIN_ATTRIBUTES.has(n) || DERIVE_HELPERS.has(n) || n === "derive",
    );
    if (!ok) unread = true;
  }
  return unread;
}

/**
 * Whether a type, `item`, carries an attribute the scan can't read: one other than the compiler's
 * own, or a derive other than std's, which writes impls of traits the scan doesn't read, Deref
 * among them; or an attribute macro, which may rewrite the type whole.
 */
function opaqueItem(table: ModuleTable, code: string, item: Item): boolean {
  const qualifiers = FN_QUALIFIERS.exec(code.slice(Math.max(0, item.at - 200), item.at));
  const attributes = attributesIn(attributesBefore(code, item.at - (qualifiers?.[0].length ?? 0)));
  return !attributes.every((a) =>
    knownAttribute(table, item.file, item.at, a, (n, args) =>
      n === "derive"
        ? topLevelParts(args).every((d) =>
            stdDerive(table, item.file, item.at, attributeParts(d).path),
          )
        : BUILTIN_ATTRIBUTES.has(n),
    ),
  );
}

/**
 * The workspace's methods and trait impls a use of a field with a view is checked against, read
 * from each of `codes`' files with its scope.
 */
function throughOf(
  table: ModuleTable,
  codes: Map<string, string>,
  scopes: Map<string, Scope>,
  trusted: Set<string>,
  called: Set<string>,
): Pick<Through, "methods" | "traits" | "blanket" | "opaque"> {
  const through: Pick<Through, "methods" | "traits" | "blanket" | "opaque"> = {
    methods: new Map(),
    traits: new Map(),
    blanket: new Set(),
    opaque: new Set(
      table.items.filter(
        (i) => i.kind === "struct" && opaqueItem(table, codes.get(i.file) ?? "", i),
      ),
    ),
  };
  const rules = new Set(
    [...codes.values()].flatMap((code) =>
      [...code.matchAll(/\b(?:macro_rules\s*!|macro)\s+(?:r#)?(\w+)/g)].map((m) => m[1] ?? ""),
    ),
  );
  const declared = new Map<string, Set<string> | undefined>();
  for (const t of table.items.filter((i) => i.kind === "trait")) {
    const name = rawless(t.name);
    const fns = /\w\s*!\s*[({[]/.test(t.text)
      ? undefined
      : new Set([...t.text.matchAll(/\bfn\s+(?:r#)?(\w+)/g)].map((m) => m[1] ?? ""));
    declared.set(name, declared.has(name) ? unionNames(declared.get(name), fns) : fns);
  }
  const resolvedIn = (file: string, named: Named, at: number) =>
    table.modulesAt(file, at).flatMap((m) => {
      const r = resolveNamed(table, m, named);
      return [...r.items, ...table.items.filter((i) => r.unresolved.has(i.name))];
    });
  // The items a name may be, and through a type alias, the items the type it names may be.
  const aliased = (file: string, n: Named, at: number, seen: Set<Item>): Item[] =>
    resolvedIn(file, n, at).flatMap((i) => {
      const target = i.kind === "type" ? /=([\s\S]*);\s*$/.exec(i.text)?.[1] : undefined;
      if (target === undefined || seen.has(i)) return [i];
      const next = new Set([...seen, i]);
      return [i, ...typePaths(target).flatMap((m) => aliased(i.file, m, i.at, next))];
    });
  // A type alias exposes what the type it names does, read where the alias is written.
  const aliasIn =
    (file: string, at: number, seen: Set<Item>) =>
    (n: Named): boolean =>
      resolvedIn(file, n, at).some((i) => {
        if (i.kind !== "type") return false;
        const target = /=([\s\S]*);\s*$/.exec(i.text)?.[1];
        const scope = scopes.get(i.file);
        if (target === undefined || scope === undefined || seen.has(i)) return true;
        return exposes(target, i.at, scope, aliasIn(i.file, i.at, new Set([...seen, i])));
      });
  for (const [file, code] of codes) {
    const scope = scopes.get(file) ?? NO_CARRIERS;
    const resolved = (named: Named, at: number) => resolvedIn(file, named, at);
    const alias = (at: number) => aliasIn(file, at, new Set());
    const { blocks, fns, bodies } = rustFunctions(code);
    if (unreadImpls(table, file, code, trusted, rules, called)) through.blanket = undefined;
    for (const block of blocks) {
      const parts = implParts(block.head);
      const own = fns.filter((f) => f.block === block && !inside(f.m.index, bodies));
      if (parts.trait === undefined) {
        const modules = table.modulesAt(file, block.start);
        if (!everyInstance(code, block.start, modules, parts)) continue;
        for (const item of resolved(block.named, block.start)) {
          const byName = through.methods.get(item) ?? new Map();
          through.methods.set(item, byName);
          for (const f of own.filter((g) => !cfgFunction(code, g.m.index))) {
            byName.set(f.fn, [
              ...(byName.get(f.fn) ?? []),
              {
                key: `${file}::${block.type}::${f.fn}`,
                exposes: exposes(f.sig, f.m.index, scope, alias(f.m.index)),
              },
            ]);
          }
        }
        continue;
      }
      const names = new Set(own.map((f) => f.fn));
      const answered = declared.has(parts.trait)
        ? unionNames(declared.get(parts.trait), names)
        : STD_TRAITS.has(parts.trait)
          ? names
          : undefined;
      const base = BLANKET.exec(parts.type);
      const param = base?.[1] ?? base?.[2];
      if (param !== undefined && parts.params.has(param)) {
        through.blanket = unionNames(through.blanket, answered);
        continue;
      }
      for (const n of typePaths(parts.type)) {
        for (const item of aliased(file, n, block.start, new Set())) {
          through.traits.set(
            item,
            through.traits.has(item) ? unionNames(through.traits.get(item), answered) : answered,
          );
        }
      }
    }
  }
  return through;
}

interface Locked {
  version: string;
  source: string | undefined;
  checksum: string | undefined;
  replace: string | undefined;
}

// Where Cargo.lock says a package from crates.io comes from. A git or path source, or a path
// `[patch]`, has another or none, and code no review read; a `[replace]` keeps it, and adds a
// `replace` naming the package built instead.
const CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index";

/** Each package Cargo.lock locks, by name: its version, source and checksum. */
function lockedPackages(lock: string): Map<string, Locked[]> {
  const out = new Map<string, Locked[]>();
  for (const block of lock.split(/^\[\[package\]\]$/m).slice(1)) {
    const field = (key: string) => new RegExp(`^${key} = "([^"]+)"$`, "m").exec(block)?.[1];
    const name = field("name");
    const version = field("version");
    if (name !== undefined && version !== undefined) {
      const locked = {
        version,
        source: field("source"),
        checksum: field("checksum"),
        replace: field("replace"),
      };
      out.set(name, [...(out.get(name) ?? []), locked]);
    }
  }
  return out;
}

/**
 * The paths of `foreign` whose every crate read is the one package Cargo.lock locks, at the version
 * and with the checksum read, from crates.io; whose reason says it read each; and no crate of which
 * a manifest renames, or takes under its name. Why each other isn't goes into `out`.
 */
function pinnedMacros(
  paths: string[],
  read: (path: string) => string,
  foreign: Record<string, ForeignMacro>,
  out: string[],
): Set<string> {
  const lock: Map<string, Locked[]> = paths.includes("Cargo.lock")
    ? lockedPackages(read("Cargo.lock"))
    : new Map();
  const manifests = paths
    .filter((p) => /(?:^|\/)Cargo\.toml$/.test(p))
    .map((p) => [p, manifestNames(p, read(p))] as const);
  const unreadable = manifests.some(([, m]) => m.failures.length > 0);
  const renamed = new Map<string, string>();
  for (const [manifest, { renames }] of manifests) {
    for (const [key, name] of renames) {
      for (const n of [key, name]) renamed.set(n.replace(/-/g, "_"), manifest);
    }
  }
  const pinned = new Set<string>();
  for (const [path, { read: crates, reason }] of Object.entries(foreign)) {
    let held = Object.keys(crates).length > 0 && !unreadable;
    for (const name of new Set([path.split("::")[0] ?? "", ...Object.keys(crates)])) {
      const manifest = renamed.get(name.replace(/-/g, "_"));
      if (manifest !== undefined) {
        held = false;
        out.push(
          `${manifest}: renames a crate to or from ${name}, which FOREIGN_MACROS trusts ${path} ` +
            "by, so the name may be another crate's: take the crate by its own name.",
        );
      }
    }
    for (const [name, { version, checksum }] of Object.entries(crates)) {
      const locked = lock.get(name) ?? [];
      if (locked.length !== 1 || locked[0]?.version !== version) {
        held = false;
        out.push(
          `standards/decoders.toml: FOREIGN_MACROS read ${path} in ${name} ${version}, but ` +
            `Cargo.lock locks ${locked.length === 0 ? "no " : ""}${name}` +
            `${locked.length === 0 ? "" : ` ${locked.map((l) => l.version).join(", ")}`}: read ` +
            "its expansion at the locked version again, and pin that version if it still writes " +
            "no impl.",
        );
      } else if (
        locked[0]?.source !== CRATES_IO ||
        locked[0].checksum !== checksum ||
        locked[0].replace !== undefined
      ) {
        held = false;
        out.push(
          `standards/decoders.toml: FOREIGN_MACROS read ${path} in ${name} ${version} from ` +
            `crates.io with checksum ${checksum}, but Cargo.lock takes it from ` +
            `${locked[0]?.source ?? "no registry"} with checksum ${locked[0]?.checksum ?? "none"}` +
            `${locked[0]?.replace === undefined ? "" : `, replaced by ${locked[0].replace}`}: ` +
            "read the expansion of the source it takes, and pin that if it still writes no impl.",
        );
      }
      if (
        !reason.includes(`${name}@${version} `) ||
        !/^read .+: expansion writes no impl$/.test(reason)
      ) {
        held = false;
        out.push(
          `standards/decoders.toml: FOREIGN_MACROS's reason for ${path} doesn't say it read ` +
            `${name}@${version}: write it as \`read <crate>@<version> <file>: expansion writes no impl\`.`,
        );
      }
    }
    if (held) pinned.add(path);
  }
  return pinned;
}

/** Each decoder of `takers`, by file, as its key: `file::Type::fn`. */
const keysOf = (takers: Map<string, string[]>) =>
  new Set([...takers].flatMap(([file, fns]) => fns.map((fn) => `${file}::${fn}`)));

/**
 * Why a function that takes bytes has no fuzz target and no reason it needs none, why a `pub` byte
 * field has no reason it holds no bytes from outside, or why an entry in a list is stale or its
 * target missing.
 */
export function decoderFailures(
  paths: string[],
  read: (path: string) => string,
  fuzzed: Record<string, string>,
  notDecoders: Record<string, string>,
  publicByteFields: Record<string, string> = {},
  foreignMacros: Record<string, ForeignMacro> = {},
): string[] {
  const out: string[] = [];
  const trusted = pinnedMacros(paths, read, foreignMacros, out);
  const called = new Set<string>();
  const found = new Set<string>();
  const publicFound = new Set<string>();
  const defined = new Set<string>();
  const sources = paths.filter((p) => /^crates\/[^/]+\/src\/.+\.rs$/.test(p));
  const testOnly = testModuleFiles(sources, read);
  const product = sources.filter((p) => !testOnly.has(p));
  const codes = new Map(product.map((file) => [file, withoutTests(rustCode(read(file)))]));
  const crates = [...new Set(product.map(crateOf))];
  const idents = crateIdents(paths, read, crates);
  const table = new ModuleTable(
    codes,
    crates.map((dir) => ({
      dir,
      idents: idents.get(dir) ?? [],
      deps: outsideDependencies(paths, read, dir),
    })),
  );
  const carriers = carriersOf(table);
  const scopes = new Map<string, Scope>();
  const through: Through = {
    active: false,
    takers: new Set(),
    methods: new Map(),
    traits: new Map(),
    blanket: new Set(),
    opaque: new Set(),
  };
  for (const file of product) scopes.set(file, fileScope(table, carriers, file, through));
  Object.assign(through, throughOf(table, codes, scopes, trusted, called));
  // A use of a field may reach its bytes by calling a decoder, which the scan is finding: start
  // from the decoders with no view read, the most there can be, and read views against the last
  // pass's until a pass finds no fewer. A cycle of calls between types so stays a decoder.
  const takersOf = () =>
    new Map(product.map((file) => [file, byteTakers(read(file), scopes.get(file))]));
  let takers = takersOf();
  through.active = true;
  for (let keys = keysOf(takers); ;) {
    through.takers = keys;
    takers = takersOf();
    const next = keysOf(takers);
    if (next.size === keys.size) break;
    keys = next;
  }
  for (const file of product) {
    const scope = scopes.get(file) ?? NO_CARRIERS;
    const whole = codes.get(file) ?? "";
    for (const line of unreadImplLines(whole)) {
      out.push(
        `${file}:${line}: an impl whose head the decoder rule can't read, so it can't tell ` +
          "what the impl is for or whether it takes bytes: balance its brackets.",
      );
    }
    const code = blankSpans(whole, implBlocks(whole));
    for (const fn of definedFunctions(read(file))) defined.add(`${file}::${fn}`);
    for (const { statement, bindings } of useStatements(table, file)) {
      for (const { path, renamed, at } of bindings) {
        const to = renamed?.split(" as ")[1];
        if (renamed === undefined || to === "_") continue;
        const from = path.at(-1) ?? "";
        if (BYTE_TYPE_NAMES.has(from) || scope.carrier({ name: from, path }, at) !== null) {
          out.push(
            `${file}: \`${renamed}\` renames a byte type, which hides it from the decoder ` +
              "rule. Use the type's own name.",
          );
        }
      }
      const named = new Set<string>();
      for (const { name, path, at } of bindings) {
        const enumPath = name === "*" ? path : path.slice(0, -1);
        const enumName = enumPath.at(-1);
        if (enumName === undefined || enumName === "") continue;
        const variants = scope.variants({ name: enumName, path: enumPath }, at);
        if (variants !== undefined && (name === "*" || variants.has(path.at(-1) ?? ""))) {
          named.add(enumName);
        }
      }
      for (const name of named) {
        out.push(
          `${file}: \`${statement}\` brings in a variant of ${name} that carries bytes by its own ` +
            "name, which hides a match on it from the decoder rule. Name it as " +
            `\`${name}::Variant\`.`,
        );
      }
    }
    for (const item of code.matchAll(/\benum\s+(?:r#)?(\w+)/g)) {
      const parsed = enumVariants(code.slice(item.index, itemEnd(code, item.index)));
      for (const v of (parsed?.variants ?? []).filter((w) => w.fields === undefined)) {
        if (BYTES_IN.test(v.text.slice(v.name.length))) {
          out.push(
            `${file}::${item[1]}::${v.name}: its fields can't be told apart, so the decoder rule ` +
              "can't see which a pattern binds bytes from: write each as `name: Type`, or `Type`.",
          );
        }
      }
    }
    for (const struct of code.matchAll(/\bstruct\s+(?:r#)?(\w+)/g)) {
      const item = code.slice(struct.index, itemEnd(code, struct.index));
      const parsed = structFields(item);
      if (parsed === undefined && BYTES_IN.test(item)) {
        out.push(
          `${file}::${struct[1]}: its fields can't be told apart, so the decoder rule can't see ` +
            "which hold bytes or whether one is pub: write each field as `name: Type`.",
        );
      }
      for (const field of (parsed?.fields ?? []).filter((f) => f.public && BYTES_IN.test(f.type))) {
        const key = `${file}::${struct[1]}::${field.name}`;
        publicFound.add(key);
        if (!(key in publicByteFields)) {
          out.push(
            `${key}: a pub byte field, which another crate can read where the decoder rule ` +
              "doesn't look: make it private and read it in a method of its type, or list it in " +
              "PUBLIC_BYTE_FIELDS with why its bytes aren't from outside.",
          );
        }
      }
    }
    for (const alias of code.matchAll(/\btype\s+(?:r#)?(\w+)[^=;]*=([^;]*);/g)) {
      if (BYTES_IN.test(alias[2] ?? "") || scope.names(alias[2] ?? "", alias.index)) {
        out.push(
          `${file}::${alias[1]}: names a byte type, which hides it from the decoder rule. ` +
            "Write the byte type in each signature instead.",
        );
      }
    }
    for (const fn of takers.get(file) ?? []) {
      const key = `${file}::${fn}`;
      found.add(key);
      if (!(key in fuzzed) && !(key in notDecoders)) {
        out.push(
          `${key}: takes bytes from outside, so it is a decoder: add a cargo-fuzz target that ` +
            "calls it and list it in FUZZED_DECODERS, or list it in NOT_DECODERS with why it " +
            "isn't one (standards/decoders.toml, docs/standards/rust.md § Tests).",
        );
      }
    }
  }
  for (const key of Object.keys(foreignMacros).filter((k) => !called.has(k))) {
    out.push(`standards/decoders.toml: FOREIGN_MACROS lists ${key}, which no product code calls.`);
  }
  for (const [key, reason] of Object.entries(publicByteFields)) {
    if (!publicFound.has(key)) {
      out.push(`standards/decoders.toml: ${key} is listed, but no such pub byte field exists.`);
    } else if (reason.trim() === "") {
      out.push(
        `standards/decoders.toml: ${key} is in PUBLIC_BYTE_FIELDS with no reason its bytes ` +
          "aren't from outside.",
      );
    }
  }
  for (const key of Object.keys(fuzzed).filter((k) => !defined.has(k))) {
    out.push(`standards/decoders.toml: ${key} is listed, but no such function exists.`);
  }
  for (const [key, reason] of Object.entries(notDecoders)) {
    if (!found.has(key)) {
      out.push(`standards/decoders.toml: ${key} is listed, but no such function takes bytes.`);
    } else if (reason.trim() === "") {
      out.push(`standards/decoders.toml: ${key} is in NOT_DECODERS with no reason it isn't one.`);
    }
  }
  for (const [key, target] of Object.entries(fuzzed)) {
    const crate = /^crates\/[^/]+/.exec(key)?.[0] ?? "";
    const file = `${crate}/fuzz/fuzz_targets/${target}.rs`;
    const path = key.slice(key.indexOf(".rs::") + 5);
    const [owner, fn] = path.includes("::") ? path.split("::") : [undefined, path];
    const code = paths.includes(file) ? rustCode(read(file)) : "";
    // A call may name its type parameters, as `edge::<T>(body)` does, within one expression.
    const turbofish = String.raw`(?:\s*::\s*<[^(){};]*>)?`;
    // A private type is reached through a trait it implements, as a `dyn Trait` or `impl Trait`:
    // the trait named so, not merely named, as `Key::Session` names a variant.
    const source = key.slice(0, key.indexOf(".rs::") + 3);
    const implemented = new RegExp(`\\bimpl\\s+(\\w+)\\s+for\\s+${owner ?? ""}\\b`, "g");
    const traits =
      owner === undefined || !paths.includes(source)
        ? []
        : [...rustCode(read(source)).matchAll(implemented)].map((m) => m[1] ?? "");
    const named =
      new RegExp(`\\b${owner ?? ""}\\b`).test(code) ||
      traits.some((name) => new RegExp(`\\b(?:dyn|impl)\\s+${name}\\b`).test(code));
    const calls =
      owner === undefined
        ? new RegExp(`\\b${fn}${turbofish}\\s*\\(`).test(code)
        : new RegExp(`\\b${owner}::${fn}${turbofish}\\s*\\(`).test(code) ||
          (named && new RegExp(`\\.${fn}${turbofish}\\s*\\(`).test(code));
    if (!paths.includes(file)) {
      out.push(`${key}: its fuzz target ${file} doesn't exist.`);
    } else if (!calls) {
      out.push(`${file}: doesn't call ${path}, the decoder FUZZED_DECODERS says it drives.`);
    }
  }
  return out;
}

/**
 * The `use` statements of `file`, in order, each with its bindings, once each however many crate
 * roots reach the file.
 */
function useStatements(
  table: ModuleTable,
  file: string,
): { statement: string; bindings: UseBinding[] }[] {
  const out = new Map<number, { statement: string; bindings: UseBinding[] }>();
  for (const module of table.modulesIn(file)) {
    for (const binding of module.bindings) {
      const known = out.get(binding.at);
      if (known === undefined) {
        out.set(binding.at, { statement: binding.statement, bindings: [binding] });
      } else if (!known.bindings.some((b) => sameBinding(b, binding))) {
        known.bindings.push(binding);
      }
    }
  }
  return [...out].toSorted(([a], [b]) => a - b).map(([, statement]) => statement);
}

const sameBinding = (a: UseBinding, b: UseBinding) =>
  a.name === b.name && a.renamed === b.renamed && a.path.join("::") === b.path.join("::");

const crateOf = (file: string) => /^crates\/[^/]+/.exec(file)?.[0] ?? "";

/** `text` split at each top-level `sep` outside strings and brackets, each part trimmed. */
function tomlSplit(text: string, sep: string, limit = Infinity): string[] {
  const parts: string[] = [];
  let start = 0;
  let quote = "";
  for (let i = 0, depth = 0; i < text.length && parts.length < limit - 1; i++) {
    const c = text[i] ?? "";
    if (quote !== "") {
      if (c === "\\" && quote === '"') i++;
      else if (c === quote) quote = "";
    } else if (c === '"' || c === "'") quote = c;
    else if (c === "[" || c === "{") depth++;
    else if (c === "]" || c === "}") depth--;
    else if (depth === 0 && c === sep) {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  return [...parts, text.slice(start)].map((p) => p.trim());
}

/** A TOML key's parts, each bare or quoted, or `undefined` when it isn't a key. */
function tomlKey(text: string): string[] | undefined {
  const parts = tomlSplit(text, ".").map((p) =>
    /^(?:([\w-]+)|"([^"\\]*)"|'([^']*)')$/
      .exec(p)
      ?.slice(1)
      .find((g) => g !== undefined),
  );
  return parts.every((p) => p !== undefined) ? parts : undefined;
}

/** A TOML string with no escapes in it, basic or literal, or `undefined` for anything else. */
const tomlString = (text: string) =>
  /^(?:"([^"\\]*)"|'([^']*)')$/
    .exec(text.trim())
    ?.slice(1)
    .find((g) => g !== undefined);

const DEPENDENCIES = /^(?:dev-|build-)?dependencies$/;

/** Whether a table's key is a dependencies table: of a package, a target or the workspace. */
const isDependencies = (key: string[]) =>
  (key.length === 1 && DEPENDENCIES.test(key[0] ?? "")) ||
  (key.length === 2 && key[0] === "workspace" && key[1] === "dependencies") ||
  (key.length === 3 && key[0] === "target" && DEPENDENCIES.test(key[2] ?? ""));

/**
 * Each dependency a manifest renames, as `[name, package]`, whichever way the TOML writes it: inline
 * (`q = { package = "x" }`), dotted (`q.package = 'x'`) or in the dependency's own table; and why a
 * `package` key in a dependencies table, or the package's `name`, can't be read as a plain string.
 */
function manifestNames(
  manifest: string,
  text: string,
): {
  name?: string | undefined;
  renames: [string, string][];
  deps: Map<string, Set<string>>;
  failures: string[];
} {
  const out: {
    name?: string | undefined;
    renames: [string, string][];
    deps: Map<string, Set<string>>;
    failures: string[];
  } = { renames: [], deps: new Map(), failures: [] };
  const unreadable = (line: string) =>
    out.failures.push(
      `${manifest}: can't read \`${line}\` for a package's name, so neither the decoder rule nor ` +
        "the signal scan can tell which crate it names: write it as a plain string " +
        '(`package = "name"`).',
    );
  const entry = (line: string, key: string[], value: string) => {
    if (key.length === 2 && key[0] === "package" && key[1] === "name") {
      out.name = tomlString(value);
      if (out.name === undefined) unreadable(line);
      return;
    }
    const at = [1, 2, 3].find((i) => isDependencies(key.slice(0, i)));
    if (at === undefined) return;
    const [dependency = "", ...rest] = key.slice(at);
    const keys = out.deps.get(dependency.replace(/-/g, "_")) ?? new Set<string>();
    out.deps.set(dependency.replace(/-/g, "_"), keys);
    if (rest[0] !== undefined) keys.add(rest[0]);
    if (rest.length === 0 && value.startsWith("{") && value.endsWith("}")) {
      for (const part of tomlSplit(value.slice(1, -1), ",").filter((p) => p !== "")) {
        const [inner = "", innerValue = ""] = tomlSplit(part, "=", 2);
        const innerKey = tomlKey(inner);
        if (innerKey === undefined) {
          keys.add("?");
          if (/\bpackage\b/.test(inner)) unreadable(line);
        } else entry(line, [...key, ...innerKey], innerValue);
      }
    } else if (rest.length === 1 && rest[0] === "package") {
      const name = tomlString(value);
      if (name === undefined) {
        keys.add("?");
        unreadable(line);
      } else out.renames.push([dependency, name]);
    } else if (rest.includes("package")) {
      keys.add("?");
      unreadable(line);
    }
  };
  let table: string[] = [];
  let header: string | undefined;
  for (const line of tomlLines(text)) {
    if (TOML_HEADER.test(line)) {
      const key = line.startsWith("[[") ? ["[["] : tomlKey(line.slice(1, -1));
      header = key === undefined ? line : undefined;
      table = key ?? [];
      continue;
    }
    // A table whose name can't be read may be a dependencies table, so a rename in it fails.
    if (header !== undefined) {
      if (/\bpackage\b["']?\s*=/.test(line)) unreadable(`${header} ${line}`);
      continue;
    }
    const [key = "", value = ""] = tomlSplit(line, "=", 2);
    const parts = tomlKey(key);
    if (parts !== undefined) entry(line, [...table, ...parts], value);
    else if (/\bpackage\b/.test(key)) unreadable(line);
  }
  return out;
}

/**
 * The names Rust code may give each crate of `crates`: its package name, with `-` as `_`, and each
 * name a manifest gives it by `package = "…"`. A name it can't read fails `cargoManifestFailures`.
 */
function crateIdents(
  paths: string[],
  read: (path: string) => string,
  crates: string[],
): Map<string, string[]> {
  const manifests = new Map(
    paths
      .filter((p) => /(?:^|\/)Cargo\.toml$/.test(p))
      .map((p) => [p, manifestNames(p, read(p))] as const),
  );
  const byPackage = new Map<string, string>();
  for (const crate of crates) {
    const name = manifests.get(`${crate}/Cargo.toml`)?.name;
    byPackage.set(name ?? crate.slice("crates/".length), crate);
  }
  const idents = new Map([...byPackage].map(([name, crate]) => [crate, [name.replace(/-/g, "_")]]));
  for (const { renames } of manifests.values()) {
    for (const [key, name] of renames) {
      const crate = byPackage.get(name);
      if (crate !== undefined) idents.get(crate)?.push(key.replace(/-/g, "_"));
    }
  }
  return idents;
}

const isOutside = (keys: Set<string> | undefined) =>
  keys !== undefined && !keys.has("path") && !keys.has("?");

/**
 * The names `dir`'s crate gives the crates outside the workspace it depends on: each dependency
 * its manifest declares that isn't a path to another crate, directly or through the workspace's
 * table, and whose entry reads cleanly. A path dependency may be a workspace crate under a name
 * nothing else gives it, so a path through it is never taken for one into a crate outside.
 */
function outsideDependencies(paths: string[], read: (path: string) => string, dir: string) {
  const deps = (manifest: string) =>
    paths.includes(manifest) ? manifestNames(manifest, read(manifest)).deps : new Map();
  const workspace = deps("Cargo.toml");
  return [...deps(`${dir}/Cargo.toml`)]
    .filter(
      ([name, keys]) =>
        isOutside(keys) && (!keys.has("workspace") || isOutside(workspace.get(name))),
    )
    .map(([name]) => name);
}

/**
 * Each crate of SIGNAL_CRATES a manifest takes under another name, which the signal scan, reading
 * that crate's kills by its name, wouldn't read; and each name a manifest gives that can't be read,
 * which may be one of those or a crate the decoder rule follows.
 */
export function cargoManifestFailures(paths: string[], read: (path: string) => string): string[] {
  return paths
    .filter((p) => /(?:^|\/)Cargo\.toml$/.test(p))
    .flatMap((manifest) => {
      const { renames, failures: unread } = manifestNames(manifest, read(manifest));
      const hidden = renames.filter(([key, name]) => SIGNAL_CRATES.includes(name) && key !== name);
      return [
        ...unread,
        ...hidden.map(
          ([key, name]) =>
            `${manifest}: renames ${name} to \`${key}\`, a name the signal scan doesn't read ` +
            `${name}'s kills by; take ${name} by its own name (docs/standards/rust.md § Signals).`,
        ),
      ];
    });
}

/** Why a crate's fuzz manifest isn't a cargo-fuzz crate of its own with exact pins. */
export function fuzzManifestFailures(manifest: string, text: string): string[] {
  const tables = tomlTables(text);
  const out: string[] = [];
  if (!(tables.get("[package.metadata]") ?? []).includes("cargo-fuzz = true")) {
    out.push(`${manifest}: a fuzz crate sets \`cargo-fuzz = true\` in [package.metadata].`);
  }
  if (!tables.has("[workspace]")) {
    out.push(
      `${manifest}: a fuzz crate is a workspace of its own (\`[workspace]\`): it builds on nightly.`,
    );
  }
  for (const header of tables.keys()) {
    if (header !== "[dependencies]" && /dependencies/.test(header)) {
      out.push(
        `${manifest}: ${header}: a fuzz crate takes its dependencies in [dependencies] only.`,
      );
    }
  }
  for (const line of tables.get("[dependencies]") ?? []) {
    const pinned = /^[\w-]+\s*=\s*"=[^"]+"$/.test(line);
    const parent = /^[\w-]+\s*=\s*\{\s*path\s*=\s*"\.\."\s*\}$/.test(line);
    if (!pinned && !parent) {
      out.push(
        `${manifest}: \`${line}\` must pin an exact version (\`"=x.y.z"\`) or be the crate it fuzzes (\`path = ".."\`).`,
      );
    }
  }
  return out;
}

const CRATE_ROOT = /^crates\/[^/]+\/(?:src\/(?:lib|main)\.rs|src\/bin\/.+|build\.rs)$/;

/** Why an unsafe module could let `unsafe` reach beyond its own file. */
export function unsafeModuleFailures(file: string, source: string): string[] {
  const out: string[] = [];
  if (CRATE_ROOT.test(file)) {
    out.push(
      `${file}: is a crate root, so its #![expect(unsafe_code)] would cover the whole crate. Keep ` +
        "the unsafe code in a module of its own (docs/standards/rust.md § Unsafe).",
    );
  }
  for (const m of rustCode(source).matchAll(/\bmod\s+\w+\s*[;{]/g)) {
    out.push(
      `${file}: \`${m[0]}\` declares a child module, which its #![expect(unsafe_code)] would ` +
        "cover too. An unsafe module has no child modules (docs/standards/rust.md § Unsafe).",
    );
  }
  return out;
}

/** Whether a crate's manifest takes the workspace's lints. */
export function inheritsWorkspaceLints(manifest: string): boolean {
  const table = /^\[lints\][ \t]*(?:#.*)?\r?$([\s\S]*?)(?=^\[|(?![\s\S]))/m.exec(manifest)?.[1];
  return table !== undefined && /^[ \t]*workspace[ \t]*=[ \t]*true\b/m.test(table);
}

// The lint levels every crate inherits, and the test allowances, as Cargo.toml and clippy.toml
// must hold them. Changing a lint level is a change to docs/standards/rust.md: make it in both
// places, and here, in one commit that says why.
export const WORKSPACE_LINTS = [
  "[workspace.lints.rust]",
  'unsafe_code = "deny"',
  'unsafe_op_in_unsafe_fn = "forbid"',
  'missing_debug_implementations = "forbid"',
  'unreachable_pub = "forbid"',
  'rust_2018_idioms = { level = "deny", priority = -1 }',
  "[workspace.lints.clippy]",
  'pedantic = { level = "deny", priority = -1 }',
  'must_use_candidate = "allow"',
  'unwrap_used = "forbid"',
  'expect_used = "forbid"',
  'panic = "forbid"',
  'todo = "forbid"',
  'unimplemented = "forbid"',
  'dbg_macro = "forbid"',
  'print_stdout = "forbid"',
  'print_stderr = "forbid"',
  'indexing_slicing = "forbid"',
  'string_slice = "forbid"',
  'unreachable = "forbid"',
  'undocumented_unsafe_blocks = "forbid"',
  'multiple_unsafe_ops_per_block = "forbid"',
  'allow_attributes = "forbid"',
  'allow_attributes_without_reason = "forbid"',
];
// The root manifest's other tables, exactly: one workspace over crates/, nothing excluded, the
// profile the hook's release build uses, and the holder's, which must unwind: the holder catches
// a panic in its terminal engine and replaces the engine, and under `abort` the panic would end
// the holder and hang its terminal up. bazhen-client is optimized in `dev`, which `test` inherits.
// Every daemon start hashes the whole holder build with bazhen-client's SHA-256, and a debug
// holder is tens of megabytes: unoptimized, that hash is most of a test daemon's start.
// Any other table (a patch, a test profile) is refused.
export const ROOT_TABLES: Record<string, string[]> = {
  "[workspace]": ['members = ["crates/*"]', 'resolver = "3"'],
  "[workspace.package]": ['edition = "2024"', 'rust-version = "1.100"', "publish = false"],
  "[profile.release]": ["lto = true", "codegen-units = 1", 'panic = "abort"', "strip = true"],
  "[profile.release-holder]": ['inherits = "release"', 'panic = "unwind"'],
  "[profile.dev.package.bazhen-client]": ["opt-level = 3"],
};
export const TOOLCHAIN_CONFIG = [
  "[toolchain]",
  'channel = "1.100.0"',
  'profile = "minimal"',
  'components = ["rustfmt", "clippy", "rust-analyzer", "rust-src"]',
];
const DISALLOWED = (path: string, reason: string) => `{ path = "${path}", reason = "${reason}" },`;
const SETS_NO_O_CLOEXEC = "it sets no O_CLOEXEC; use std::fs::OpenOptions, which does";
// A task nothing awaits loses its error (docs/standards/rust.md § Async and the daemon).
const UNOWNED_TASK = "every task has an owner: spawn through a TaskTracker or a JoinSet";

export const CLIPPY_CONFIG = [
  "allow-unwrap-in-tests = true",
  "allow-expect-in-tests = true",
  "allow-panic-in-tests = true",
  "allow-indexing-slicing-in-tests = true",
  "max-struct-bools = 4",
  // One line: an entry the formatter wraps is read joined (tomlLines).
  [
    "disallowed-methods = [",
    DISALLOWED("rustix::fs::open", SETS_NO_O_CLOEXEC),
    DISALLOWED("rustix::fs::openat", SETS_NO_O_CLOEXEC),
    DISALLOWED(
      "rustix::io::dup",
      "the copy has no FD_CLOEXEC; use OwnedFd::try_clone, which sets it",
    ),
    DISALLOWED("rustix::net::socket", "it sets no SOCK_CLOEXEC; use std's sockets, which do"),
    DISALLOWED(
      "rustix::net::socketpair",
      "it sets SOCK_CLOEXEC only if asked; use UnixStream::pair, which does",
    ),
    DISALLOWED(
      "rustix::net::accept",
      "it sets no SOCK_CLOEXEC; use UnixListener::accept, which does",
    ),
    DISALLOWED(
      "rustix::net::acceptfrom",
      "it sets no SOCK_CLOEXEC; use UnixListener::accept, which does",
    ),
    DISALLOWED(
      "rustix::net::socket_with",
      "it sets SOCK_CLOEXEC only if asked; use std's sockets, which do",
    ),
    DISALLOWED(
      "rustix::net::accept_with",
      "it sets SOCK_CLOEXEC only if asked; use UnixListener::accept, which does",
    ),
    DISALLOWED(
      "rustix::net::acceptfrom_with",
      "it sets SOCK_CLOEXEC only if asked; use UnixListener::accept, which does",
    ),
    DISALLOWED("tokio::spawn", UNOWNED_TASK),
    DISALLOWED("tokio::task::spawn", UNOWNED_TASK),
    DISALLOWED(
      "rustix::net::recvmsg",
      "fds it receives have no FD_CLOEXEC unless asked; the holder receives none",
    ),
    "]",
  ].join(" "),
];

export const DENY_CONFIG = [
  "[graph]",
  "all-features = true",
  // One line: an entry the formatter wraps is read joined (tomlLines).
  'targets = [ "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "x86_64-apple-darwin", ' +
    '"aarch64-apple-darwin", ]',
  "[advisories]",
  'yanked = "deny"',
  "[licenses]",
  'allow = ["Apache-2.0", "BSD-3-Clause", "MIT", "Unicode-3.0"]',
  "include-dev = true",
  "private = { ignore = true }",
  "[bans]",
  'multiple-versions = "deny"',
  'wildcards = "deny"',
  "allow-wildcard-paths = true",
  "deny = [ " +
    [
      ["sysinfo", "Process::kill signals any pid"],
      ["psutil", "Process::kill signals any pid"],
      ["heim", "Process::kill signals any pid"],
      ["kill_tree", "kill_tree signals any pid's tree"],
      ["pidfd", "PidFd::from_pid holds any pid to signal"],
    ]
      .map(
        ([name, why]) => `{ crate = "${name}", reason = "${why}; signal through a chokepoint" }, `,
      )
      .join("") +
    "]",
  "[sources]",
  'unknown-registry = "deny"',
  'unknown-git = "deny"',
];

// The make targets that run the Rust gates, exactly, and the steps of `check` and `format-check` that
// run each of them. The commands themselves are fixed in crates/bazhen-xtask/src/gate.rs; the
// tests run under a cap like any. `check` also runs `rust-schema-check`, the Rust schema's
// generator and its leak checks, which nothing else after a merge runs.
const GATE = "scripts/xtask.sh xtask gate";
export const RUST_GATE_TARGETS: Record<string, string> = {
  "gate-fmt": `${GATE} fmt`,
  "lint-rust": `${GATE} lint`,
  deny: `${GATE} deny`,
  "test-rust": `scripts/xtask.sh capped --memory 4G --time 30m -- ${GATE} test`,
};
export const GATE_STEPS: Record<string, readonly string[]> = {
  check: ["format-check", "lint-rust", "deny", "test-rust", "rust-schema-check"],
  "format-check": ["gate-fmt"],
};

// The halves of `check` CI runs as steps of their own, and the one step of it CI leaves to
// test-rust-all, which runs the same nextest run with the ignored tests as well. Together they run
// each of check's steps, and nothing else.
export const CHECK_HALVES: readonly string[] = ["check-ts", "check-rust"];
export const CHECK_LEFT_TO_CI = "test-rust";

// cargo's target runner, which caps every test binary, and cargo-mutants' test tool, nextest,
// which runs no doctests: rustdoc starts those without the runner (docs/standards/testing.md
// § Memory and time caps).
export const CARGO_CONFIG = [
  "[target.'cfg(all())']",
  'runner = ["scripts/capped-runner.sh", "--test-binary", "--"]',
  "[alias]",
  'xtask = [ "run", "--quiet", "--locked", "--package", "bazhen-xtask", "--config", ' +
    `"target.'cfg(all())'.runner=['env']", "--config", "build.rustc-wrapper=''", ` +
    `"--config", "build.rustc-workspace-wrapper=''", "--config", "build.rustc='rustc'", "--", ]`,
];
// scripts/xtask.sh, which every Rust gate script runs through, less its comments and blank lines:
// it builds xtask where no cargo config or caller's variable reaches the build, and runs it
// itself, so no target runner stands in for it.
export const XTASK_WRAPPER = [
  "#!/bin/sh",
  "set -u",
  "refuse() {",
  '  echo "scripts/xtask.sh: $*" >&2',
  "  exit 1",
  "}",
  '[ "$#" -gt 0 ] || refuse "name a rail. The rails: bench-engine, bench-hook, build-notify, capped, falsify, font-terminal, test-real, xtask."',
  "case $1 in",
  "  bench-engine)",
  "    package=bazhen-tools",
  '    bin="bench-engine"',
  '    members="bazhen-tools bazhen-rails"',
  "    ;;",
  "  bench-hook)",
  "    package=bazhen-tools",
  '    bin="bench-hook"',
  '    members="bazhen-tools bazhen-rails"',
  "    ;;",
  "  build-notify)",
  "    package=bazhen-tools",
  '    bin="build-notify"',
  '    members="bazhen-tools bazhen-rails"',
  "    ;;",
  "  capped)",
  "    package=bazhen-capped",
  "    bin=bazhen-capped",
  '    members="bazhen-capped bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-pid bazhen-rails"',
  "    ;;",
  "  falsify)",
  "    package=bazhen-falsify",
  "    bin=bazhen-falsify",
  '    members="bazhen-falsify bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-pid bazhen-rails"',
  "    ;;",
  "  font-terminal)",
  "    package=bazhen-tools",
  '    bin="font-terminal"',
  '    members="bazhen-tools bazhen-rails"',
  "    ;;",
  "  test-real)",
  "    package=bazhen-test-real",
  "    bin=bazhen-test-real",
  '    members="bazhen-test-real bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-pid bazhen-rails"',
  "    ;;",
  "  xtask)",
  "    package=bazhen-xtask",
  "    bin=bazhen-xtask",
  '    members="bazhen-xtask bazhen-rails"',
  "    ;;",
  '  *) refuse "$1 is no rail. The rails: bench-engine, bench-hook, build-notify, capped, falsify, font-terminal, test-real, xtask." ;;',
  "esac",
  "shift",
  'root=$(cd -- "$(dirname -- "$0")/.." && pwd -P) || exit 1',
  'toolchain=$(sed -n \'s/^channel = "\\([0-9.]*\\)"$/\\1/p\' "$root/rust-toolchain.toml")',
  '[ -n "$toolchain" ] || refuse "rust-toolchain.toml names no channel this can read."',
  "home=${HOME:-}",
  'case $home in /*) ;; *) refuse "HOME names no full path." ;; esac',
  "cargo_home=${CARGO_HOME:-$home/.cargo}",
  'case $cargo_home in /*) ;; *) refuse "CARGO_HOME names no full path." ;; esac',
  "rustup_home=${RUSTUP_HOME:-$home/.rustup}",
  "build=$root/target/xtask",
  "for name in config config.toml; do",
  '  if [ -e "/.cargo/$name" ] || [ -L "/.cargo/$name" ]; then',
  '    refuse "cargo would read /.cargo/$name while it builds $bin. Remove it."',
  "  fi",
  "done",
  'mkdir -p -- "$cargo_home/registry" "$cargo_home/git" || exit 1',
  'registry=$(cd -P -- "$cargo_home/registry" && pwd -P) || exit 1',
  'git=$(cd -P -- "$cargo_home/git" && pwd -P) || exit 1',
  "own_home=$build/cargo-homes/$(printf '%s\\n%s\\n' \"$registry\" \"$git\" | cksum | cut -d ' ' -f 1)",
  'mkdir -p -- "$own_home" || exit 1',
  "own_link() {",
  '  [ "$(readlink -- "$own_home/$1")" = "$2" ] && return',
  '  ln -sn -- "$2" "$own_home/$1" 2>/dev/null',
  '  [ "$(readlink -- "$own_home/$1")" = "$2" ] ||',
  '    refuse "couldn\'t make $own_home/$1 a link to $2, the downloads its cargo home is named for."',
  "}",
  'own_link registry "$registry"',
  'own_link git "$git"',
  "for name in config config.toml; do",
  '  if [ -e "$own_home/$name" ] || [ -L "$own_home/$name" ]; then',
  '    refuse "the build\'s own cargo home has a $name."',
  "  fi",
  "done",
  "bare() {",
  '  (cd / && env -i PATH="${PATH:-}" HOME="$home" RUSTUP_HOME="$rustup_home" \\',
  '    RUSTUP_TOOLCHAIN="$toolchain" CARGO_HOME="$own_home" CARGO_TARGET_DIR="$build" "$@")',
  "}",
  "isolated() {",
  '  bare cargo "$@" --quiet --locked --manifest-path "$root/Cargo.toml"',
  "}",
  "clean() {",
  "  set --",
  "  for member in $members; do",
  '    set -- "$@" --package "$member"',
  "  done",
  '  isolated clean "$@"',
  "}",
  "runs=$build/runs",
  'mkdir -p -- "$runs" || exit 1',
  '[ -d "$runs" ] && [ ! -L "$runs" ] || refuse "$runs is no folder of its own."',
  'find -P "$runs" -mindepth 1 -maxdepth 1 -type d -name "$bin.*" -mmin +1440 -exec sh -c \'',
  "  bin=$1",
  "  shift",
  "  for old do",
  '    held=$(ls -A -- "$old" 2>/dev/null)',
  '    if [ -z "$held" ] || [ "$held" = "$bin" ]; then',
  '      [ -z "$held" ] || rm -f -- "$old/$held" 2>/dev/null',
  '      rmdir -- "$old" 2>/dev/null && continue',
  "    fi",
  '    [ -e "$old" ] || [ -L "$old" ] || continue',
  "    echo \"scripts/xtask.sh: left $old, a day old, which holds more than a run'\\''s link.\" >&2",
  '  done\' sh "$bin" {} + || echo "scripts/xtask.sh: couldn\'t sweep $runs." >&2',
  'run=$(mktemp -d "$runs/$bin.XXXXXX") || refuse "couldn\'t make a folder in $runs."',
  "link=$run/$bin",
  "lock=$build/lock",
  "lock_wait=${BAZHEN_XTASK_LOCK_WAIT:-600}",
  "case $lock_wait in '' | *[!0-9]*) refuse \"BAZHEN_XTASK_LOCK_WAIT names no whole number of seconds.\" ;; esac",
  "holds_lock=0",
  "alive() {",
  '  ps -p "$1" >/dev/null 2>&1',
  "  case $? in",
  "    0) return 0 ;;",
  "    1) return 1 ;;",
  '    *) refuse "couldn\'t ask ps whether pid $1, which holds $lock, is running." ;;',
  "  esac",
  "}",
  "take_over() {",
  '  ln -sn -- "$$" "$lock.taking" 2>/dev/null || return 1',
  '  if [ "$(readlink -- "$lock.taking" 2>/dev/null)" != "$$" ]; then',
  '    rm -f -- "$lock.taking/$$"',
  "    return 1",
  "  fi",
  '  [ "$(readlink -- "$lock" 2>/dev/null)" = "$1" ] && rm -f -- "$lock"',
  '  rm -f -- "$lock.taking"',
  "}",
  "release() {",
  '  [ "$holds_lock" = 1 ] || return 0',
  "  holds_lock=0",
  '  [ "$(readlink -- "$lock" 2>/dev/null)" = "$$" ] && rm -f -- "$lock"',
  "}",
  "not_a_lock() {",
  '  refuse "$lock is no symlink, so no run\'s lock. Remove it."',
  "}",
  "acquire() {",
  "  ticks=0",
  "  last=",
  "  misses=0",
  "  while :; do",
  '    if [ -e "$lock" ] && [ ! -L "$lock" ]; then',
  "      not_a_lock",
  "    fi",
  '    if made=$(ln -sn -- "$$" "$lock" 2>&1); then',
  '      [ "$(readlink -- "$lock" 2>/dev/null)" = "$$" ] && break',
  '      rm -f -- "$lock/$$"',
  "      not_a_lock",
  "    fi",
  '    if ! holder=$(readlink -- "$lock" 2>/dev/null); then',
  "      misses=$((misses + 1))",
  '      [ "$misses" -lt 3 ] || refuse "couldn\'t make $lock: $made"',
  "      continue",
  "    fi",
  "    misses=0",
  "    case $holder in",
  '      \'\' | *[!0-9]*) refuse "$lock names no pid but \\"$holder\\". Remove it." ;;',
  "    esac",
  '    if { [ "$holder" = "$$" ] || ! alive "$holder"; } && take_over "$holder"; then',
  "      continue",
  "    fi",
  '    if [ "$holder" != "$last" ]; then',
  "      last=$holder",
  "      ticks=0",
  "    fi",
  '    if [ "$ticks" -ge $((lock_wait * 5)) ]; then',
  '      refuse "waited $lock_wait s for pid $holder to build in $build and let go of $lock." \\',
  '        "If no scripts/xtask.sh run is building there, remove $lock and $lock.taking."',
  "    fi",
  "    sleep 0.2",
  "    ticks=$((ticks + 1))",
  "  done",
  "  holds_lock=1",
  "}",
  "cleans=$build/cleans-$bin",
  "cleans_so_far() {",
  '  if [ ! -e "$cleans.$1" ] && [ ! -L "$cleans.$1" ]; then',
  "    echo 0",
  "    return",
  "  fi",
  '  n=$(cat -- "$cleans.$1" 2>/dev/null) || n=',
  "  case $n in '' | *[!0-9]* | ??????????* | 0?*) n= ;; esac",
  '  echo "$n"',
  "}",
  "count_clean() {",
  '  if ! { printf \'%s\\n\' "$2" >"$cleans.$1.$$" && mv -f -- "$cleans.$1.$$" "$cleans.$1"; }; then',
  '    refuse "couldn\'t count a clean in $cleans.$1."',
  "  fi",
  "}",
  "began=$(cleans_so_far started)",
  'trap \'release; rm -f -- "$link"; rmdir -- "$run"\' EXIT',
  "acquire",
  "cargo_build() {",
  '  isolated build --package "$package" --bin "$bin" --message-format=json-render-diagnostics',
  "}",
  "named_exe() {",
  '  exes=$(printf \'%s\\n\' "$built" | sed -n \'s/.*"executable":"\\([^"\\\\]*\\)".*/\\1/p\')',
  '  [ "$(printf \'%s\\n\' "$exes" | grep -c .)" = 1 ] || return 1',
  "  exe=$exes",
  "}",
  "inputs() {",
  "  set --",
  "  for member in $members; do",
  '    set -- "$@" "crates/$member"',
  "  done",
  "  for name in config config.toml; do",
  '    if [ -e "$root/.cargo/$name" ] || [ -L "$root/.cargo/$name" ]; then',
  '      set -- "$@" ".cargo/$name"',
  "    fi",
  "  done",
  '  set -- "$@" Cargo.toml Cargo.lock rust-toolchain.toml scripts/xtask.sh \\(',
  "  or=",
  "  for member in $members; do",
  "    for output in target corpus artifacts coverage; do",
  '      set -- "$@" ${or:+"$or"} -path "crates/$member/fuzz/$output"',
  "      or=-o",
  "    done",
  "  done",
  '  files=$(cd -- "$root" && find "$@" \\) -prune -o ! -type d -exec cksum {} +) || return 1',
  "  versions=$(bare cargo -V && bare rustc -vV) || return 1",
  "  printf '%s\\n' \"$files\" | LC_ALL=C sort",
  "  printf '%s\\n' \"$versions\"",
  "}",
  "trusted=$build/trusted-$bin",
  "inputs=$(inputs) || inputs=",
  "reused=0",
  "tried=0",
  'if [ -n "$inputs" ] && [ "$(cat -- "$trusted.inputs" 2>/dev/null)" = "$inputs" ]; then',
  '  if built=$(cargo_build 2>/dev/null) && named_exe && ln -P -- "$trusted" "$link" 2>/dev/null &&',
  '    cmp -s "$exe" "$link"; then',
  "    reused=1",
  "  else",
  "    tried=1",
  '    rm -f -- "$link" || refuse "couldn\'t remove $link to build $bin after a clean."',
  "  fi",
  "fi",
  "cleaned=0",
  'if [ "$reused" = 0 ]; then',
  "  started=$(cleans_so_far started)",
  "  ended=$(cleans_so_far ended)",
  '  if [ "$tried" = 0 ] && [ -n "$began" ] && [ -n "$started" ] && [ -n "$ended" ] &&',
  '    [ "$ended" -gt "$began" ] && [ "$ended" -le "$started" ]; then',
  "    : # Built on the clean a run ahead of this one made, which that run records.",
  "  else",
  '    rm -f -- "$trusted" "$trusted".* || refuse "couldn\'t remove $trusted, the last cleaned build\'s copy."',
  '    rm -f -- "$cleans.started."* "$cleans.ended."*',
  "    case $started in '' | 999999999) started=0 ;; esac",
  "    next=$((started + 1))",
  '    count_clean started "$next"',
  '    clean || refuse "cargo couldn\'t remove the $bin it built before."',
  '    count_clean ended "$next"',
  "    cleaned=1",
  "  fi",
  "  for attempt in 1 2 3; do",
  '    built=$(cargo_build) || refuse "cargo couldn\'t build $bin."',
  '    named_exe || refuse "cargo named no single executable for $bin this can run."',
  '    ln -P -- "$exe" "$link" 2>/dev/null && break',
  '    [ "$attempt" = 3 ] || continue',
  '    if [ ! -e "$exe" ] && [ ! -L "$exe" ]; then',
  "      refuse \"couldn't link $exe, which cargo named for $bin: other runs' cleans removed it, three times.\"",
  "    fi",
  '    refuse "couldn\'t hard-link $exe, which cargo named for $bin, into $run." \\',
  '      "Runs need target/ on a filesystem that allows hard links."',
  "  done",
  "fi",
  'if [ "$cleaned" = 1 ] && [ -n "$inputs" ] && [ "$(inputs)" = "$inputs" ]; then',
  '  if ! { new=$(mktemp "$trusted.new.XXXXXX") && cp -p -- "$link" "$new" && mv -f -- "$new" "$trusted" &&',
  '    new=$(mktemp "$trusted.inputs.new.XXXXXX") && printf \'%s\\n\' "$inputs" >"$new" &&',
  '    mv -f -- "$new" "$trusted.inputs"; }; then',
  '    rm -f -- "$trusted" "$trusted".*',
  '    refuse "couldn\'t keep a copy of the $bin it built, and its inputs, in $trusted."',
  "  fi",
  "fi",
  "release",
  '[ -x "$link" ] || refuse "cargo named $exe for $bin, which isn\'t an executable."',
  "unset CARGO_MANIFEST_DIR",
  "BAZHEN_RAIL_ROOT=$root",
  "BAZHEN_RAIL_LINK=$link",
  "export BAZHEN_RAIL_ROOT BAZHEN_RAIL_LINK",
  'exec "$link" "$@"',
];

/** A shell script's lines, less its comments and blank lines. */
const shellLines = (text: string): string[] =>
  text.split("\n").filter((line) => line.trim() !== "" && !/^\s*#(?!!)/.test(line));

export const MUTANTS_CONFIG = ['test_tool = "nextest"'];

// nextest's one config: a test group that caps how many of xtask's wrapper tests build xtask at
// once, so their rustc processes fit under make test-rust's memory cap, and how many of falsify's
// rail cases, which build capped through scripts/xtask.sh at each step, run at once, for the same
// cap. It sets no profile key, so nextest's defaults choose which tests run, as everywhere
// else.
export const NEXTEST_CONFIG = [
  "[test-groups]",
  "xtask-builds = { max-threads = 4 }",
  "[[profile.default.overrides]]",
  'filter = "binary_id(bazhen-xtask::wrapper)"',
  'test-group = "xtask-builds"',
  "[[profile.default.overrides]]",
  'filter = "binary_id(bazhen-falsify::rail)"',
  'test-group = "xtask-builds"',
  "[profile.default]",
  'default-filter = "not binary_id(bazhen-capped::namespace)"',
  "[profile.namespace]",
  'default-filter = "binary_id(bazhen-capped::namespace)"',
];

// What starts tests: vitest, playwright, nextest, cargo-mutants, cargo-fuzz, cargo test and bench,
// and the scripts that run one of those. A script step that does runs under the capped rail, at
// most at these caps.
const TEST_RUNNER =
  /\b(?:vitest|playwright|cargo-(?:nextest|mutants|fuzz)|cargo\s+(?:\+\S+\s+)?(?:test|bench|nextest|mutants|fuzz)|(?:cargo|xtask\.sh) xtask gate test|xtask\.sh (?:bench-hook|bench-engine|falsify|test-real)|falsify\.ts)\b/;
const CAPPED_STEP = new RegExp(
  "^(?:\\.\\./)*scripts/xtask\\.sh capped --memory (\\d+)G --time (\\d+)m" +
    `(?: ${COUNTED_KILLS_FLAG})? -- \\S`,
);
export const MAX_CAP = { gib: 24, minutes: 120 };

export const COUNTED_KILLS_TARGETS: ReadonlySet<string> = new Set(
  STANDARDS_LISTS.COUNTED_KILLS_TARGETS,
);

/**
 * Why a package.json's scripts, or the Makefile's targets as `noun` says, would start tests without a cap,
 * or with one too big to bite, or would let a memory kill pass where `countsKills` doesn't name
 * the script.
 */
export function cappedScriptFailures(
  file: string,
  scripts: Record<string, string>,
  noun = "script",
  countsKills: ReadonlySet<string> = new Set(),
): string[] {
  const out: string[] = [];
  for (const [name, script] of Object.entries(scripts)) {
    if (script.includes(COUNTED_KILLS_FLAG) && !countsKills.has(name)) {
      out.push(
        `${file}: the "${name}" ${noun} passes capped \`${COUNTED_KILLS_FLAG}\`, which only a ` +
          "target that counts its tests' memory kills may (COUNTED_KILLS_TARGETS in " +
          "standards/tests.toml): anywhere else a memory kill fails the run.",
      );
    }
    if (!TEST_RUNNER.test(script)) continue;
    if (/[|;\n\r`]|\$\(|(?<!&)&(?!&)/.test(script)) {
      out.push(
        `${file}: the "${name}" ${noun} starts tests, so it joins its steps with \`&&\` alone: ` +
          "a `|`, `;`, `&`, line break or command substitution could run one round its cap.",
      );
      continue;
    }
    for (const step of script.split("&&").map((s) => s.trim())) {
      if (!TEST_RUNNER.test(step)) continue;
      const capped = CAPPED_STEP.exec(step);
      if (capped === null) {
        out.push(
          `${file}: the "${name}" ${noun} starts tests without a memory and time cap. Run the ` +
            "step as `scripts/xtask.sh capped --memory <n>G --time <n>m -- <command>` " +
            "(docs/standards/testing.md § Memory and time caps).",
        );
      } else if (Number(capped[1]) > MAX_CAP.gib || Number(capped[2]) > MAX_CAP.minutes) {
        out.push(
          `${file}: the "${name}" ${noun}'s cap is above ${MAX_CAP.gib}G or ` +
            `${MAX_CAP.minutes}m (MAX_CAP in scripts/check-standards.ts), too big to bite.`,
        );
      }
    }
  }
  return out;
}

const RUST_FLAG_EXEMPT = STANDARDS_LISTS.RUST_FLAG_EXEMPT;
const LINT_FLAG =
  /(?:\b|_)rust(?:doc)?flags\b|rustc[-_](?:workspace[-_])?wrapper|\bcargo_alias_|cap-lints/i;

// The Makefile is the repository's menu: its targets are every command the repository runs. It is
// read here as make reads it and held to what made the commands safe to run: every target runs
// afresh, every step that starts tests runs under a cap, a target's deps run in order and get none
// of its ARGS, the gates run their pinned commands, and `check` runs each gate. Anything make would
// read that this doesn't (another makefile, an include, a variable, a pattern rule, a recipe line
// whose failure make ignores) is refused, so no target can run something round these rules.
const MAKEFILE = "Makefile";
// GNUmakefile and makefile are read before Makefile, and a .mk file is one a recipe would include.
const OTHER_MAKEFILE = /(?:^|\/)(?:GNUmakefile|[Mm]akefile)$|\.mk$/;
// The Makefile's settings, exactly: ARGS reaches the named target's own command alone, as neither
// a dep's make nor one a script starts inherits it, and sub-makes say nothing of directories.
export const MAKEFILE_SETTINGS = [
  "MAKE := $(MAKE_COMMAND)",
  "MAKEFLAGS += --no-print-directory",
  "MAKEOVERRIDES :=",
  "unexport ARGS",
];
/** What a recipe appends to its own command: the words a person put in ARGS, unexpanded by make. */
export const OWN_ARGS = "$(value ARGS)";
// OWN_ARGS as arguments of their own: a whole word, not after a redirection or an escaped space.
const OWN_WORDS = /(?<![<>\\]\s*)(?<=^|\s)\$\(value ARGS\)(?=\s|$)/;
// `make help`, the menu: each target that has a `##`, with what follows it. The menu is what
// documents a target, so the docs may name only those.
export const HELP_COMMAND =
  '@exec awk -F \':.*## \' \'BEGIN { print "make <target> [ARGS=\\"<its arguments>\\"]\\n" } ' +
  '/^[a-z][a-z0-9-]*:.*## / { printf "  %-22s %s\\n", $$1, $$2 }\' Makefile';
// The only command lines that take no ARGS, by target, each with why. Every other passes the words
// a person put in ARGS on to its program, so `make <target> ARGS=…` never drops them unseen.
export const ARGLESS_LINES: Readonly<
  Record<string, { readonly line: string; readonly why: string }>
> = {
  help: { line: HELP_COMMAND, why: "the menu lists every target, and takes nothing" },
  "web-build": {
    line: "exec chmod -R g-w,o-w apps/web/dist",
    why: "it fixes the build's permissions after vite, whose line takes the ARGS",
  },
};
// A target's own command, a line per program: `exec <program>`, after a `cd <dir> &&` at most. make
// passes a SIGTERM to its children alone, and a shell left between make and the program dies of it
// and leaves the program running.
const EXEC_LINE = /^[@\s+-]*(?:cd [^\s;&|<>()`'"]+ && )?exec \S/;
// What runs a second program, or one round the exec, once quoted text and arithmetic are left out.
const SHELL_OPERATOR = /&&|\|\||[;&|`]|\$\$\(/;
/** The command substitutions in a shell's text, each as the operator that starts it. */
const substitutions = (text: string) =>
  [...text.matchAll(/`|\$\$\(/g)].map(([found]) => found).join(" ");

/** Whether the `$$((` that ends just before `from` is arithmetic: its `)` is followed by another. */
function closesArithmetic(text: string, from: number): boolean {
  let depth = 0;
  for (let i = from; i < text.length; i++) {
    if (text[i] === "(") depth++;
    else if (text[i] === ")" && depth > 0) depth--;
    else if (text[i] === ")") return text[i + 1] === ")";
  }
  return false;
}

/**
 * `text` with each `$$((` that opens arithmetic, which runs nothing, written `((`, and what it holds
 * kept, a substitution in it included. bash reads `$((` as arithmetic only where the `)` that
 * matches its second `(` is followed by another, so `$$((true) )` stays a command substitution.
 */
function withoutArithmetic(text: string): string {
  let out = "";
  let from = 0;
  for (let at = text.indexOf("$$((", from); at !== -1; at = text.indexOf("$$((", from)) {
    out += text.slice(from, at) + (closesArithmetic(text, at + 4) ? "((" : "$$((");
    from = at + 4;
  }
  return out + text.slice(from);
}
// The targets whose deps run at once, each with why. Anywhere else deps run one at a time, in
// order: a dep may build what the next one runs.
export const PARALLEL_TARGETS: Record<string, string> = {
  dev: "its two servers never exit, so run in order the first would hold the second off forever",
};
const TARGET_NAME = /^[a-z][a-z0-9-]*$/;
// The only package.json scripts: pnpm's own install hook, which make can't start.
export const PACKAGE_SCRIPTS: Record<string, Record<string, string>> = {
  "package.json": { prepare: "husky" },
};

/** A target of the Makefile: its `##` text, its deps in the order they run, and its own command. */
export interface MakeTarget {
  readonly line: number;
  readonly doc: string | undefined;
  readonly deps: string[];
  readonly parallel: boolean;
  readonly command: string | undefined;
}

/** Where in the Makefile a failure is. */
const makefileAt = (line: number) => `${MAKEFILE}:${line}`;

/** The Makefile's lines, each continued line joined to the one it continues, with where it began. */
function logicalLines(text: string): { line: number; text: string }[] {
  const out: { line: number; text: string }[] = [];
  const raw = text.split("\n");
  for (let i = 0; i < raw.length; i++) {
    const start = i;
    let line = raw[i] ?? "";
    while (line.endsWith("\\") && i + 1 < raw.length) {
      i++;
      line = `${line.slice(0, -1).trimEnd()} ${(raw[i] ?? "").trim()}`;
    }
    out.push({ line: start + 1, text: line });
  }
  return out;
}

/** Why a recipe line's text names something of make's other than $(MAKE), ARGS and `$$`. */
function makeReferences(text: string): string[] {
  const rest = text.replaceAll("$$", "").replaceAll("$(MAKE)", "").replaceAll(OWN_ARGS, "");
  return [...rest.matchAll(/\$(?:\([^)]*\)?|\{[^}]*\}?|.?)/g)].map(([found]) => found);
}

/**
 * The Makefile's targets by name, read as make reads it, and why it holds something this doesn't
 * read or a target breaks the rules above.
 */
export function makefileTargets(text: string): {
  targets: Map<string, MakeTarget>;
  failures: string[];
} {
  const targets = new Map<string, MakeTarget>();
  const problems: string[] = [];
  const phony = new Set<string>();
  const settings = new Set<string>();
  let current: { name: string; line: number; doc: string | undefined } | undefined;
  let deps: string[] = [];
  let parallel = false;
  let command: string | undefined;
  let recipeLines = 0;
  const close = () => {
    if (current === undefined) return;
    if (recipeLines === 0) {
      problems.push(
        `${makefileAt(current.line)}: the "${current.name}" target has no recipe; it runs nothing.`,
      );
    }
    targets.set(current.name, { line: current.line, doc: current.doc, deps, parallel, command });
    current = undefined;
  };
  for (const { line, text: raw } of logicalLines(text)) {
    if (raw.startsWith("\t")) {
      if (current === undefined) {
        problems.push(
          `${makefileAt(line)}: a recipe line that follows no target's line or recipe directly.`,
        );
        continue;
      }
      recipeLines++;
      const body = raw.slice(1).trim();
      const name = current.name;
      const prefix = /^[@\s]*([-+])/.exec(body);
      if (prefix !== null) {
        problems.push(
          `${makefileAt(line)}: the "${name}" target starts a line with \`${prefix[1]}\`: \`-\` would pass a ` +
            "failing line and `+` would run one under `make -n`.",
        );
      }
      for (const found of makeReferences(body)) {
        problems.push(
          `${makefileAt(line)}: the "${name}" target names \`${found}\`, which scripts/check-standards.ts ` +
            "doesn't read: a recipe names make's $(MAKE) and $(value ARGS) alone, and writes the " +
            "shell's `$` as `$$`.",
        );
      }
      const words = body.split(/\s+/);
      if (words[0] === "$(MAKE)" && !/[;&|<>`]|\$\(/.test(body.replaceAll("$(MAKE)", ""))) {
        const jobs = /^-j(\d+)$/.exec(words[1] ?? "");
        const named = words.slice(jobs === null ? 1 : 2);
        if (command !== undefined) {
          problems.push(
            `${makefileAt(line)}: the "${name}" target runs a dep after its own command; deps come first.`,
          );
        }
        if (jobs !== null) {
          if (PARALLEL_TARGETS[name] === undefined || Number(jobs[1]) !== named.length) {
            problems.push(
              `${makefileAt(line)}: the "${name}" target runs its deps at once: only the targets ` +
                "PARALLEL_TARGETS in scripts/check-standards.ts lists may, each with as many jobs " +
                "as deps. Run each dep on a line of its own, so they run in order under `make -j` too.",
            );
          }
          parallel = true;
        } else if (named.length !== 1) {
          problems.push(
            `${makefileAt(line)}: the "${name}" target's \`$(MAKE)\` line must run one dep and nothing ` +
              "else: two goals of one make run at once under `make -j`, and a variable or option " +
              "runs another command than the dep's own.",
          );
        }
        deps.push(...named.filter((dep) => TARGET_NAME.test(dep)));
      } else if (body.includes("$(MAKE)")) {
        problems.push(
          `${makefileAt(line)}: the "${name}" target runs $(MAKE) inside a command; a dep is a ` +
            "`$(MAKE) <dep>` line of its own.",
        );
      } else {
        // A double-quoted string still runs what a backtick or `$(` in it names, so those stay.
        const unquoted = withoutArithmetic(body)
          .replace(EXEC_LINE, "")
          .replaceAll(OWN_ARGS, "")
          .replaceAll(/\$\$\{[^}`(]*\}/g, "")
          .replaceAll(/'[^']*'|"(?:[^"\\]|\\.)*"/g, (quoted) =>
            quoted.startsWith("'") ? "" : substitutions(quoted.replaceAll(/\\./g, "")),
          );
        if (!EXEC_LINE.test(body) || SHELL_OPERATOR.test(unquoted)) {
          problems.push(
            `${makefileAt(line)}: the "${name}" target's command line must be one program, ` +
              "`exec`ed after a `cd <dir> &&` at most: make passes a SIGTERM to its children alone, " +
              "so a shell left between make and the program would leave it running.",
          );
        }
        // Quoted, ARGS would reach the program as one word; after a `#`, as none. Joined to other
        // text, `\"`, `A=` or `'a'`, its first word would be joined to it, and after a redirection
        // or an escaped space, a file's name or a part of the word before it.
        const bare = body.replaceAll(/'[^']*'|"(?:[^"\\]|\\.)*"/g, "''");
        const takesArgs = OWN_WORDS.test(bare) && !/(?:^|\s)#/.test(bare);
        if (!takesArgs && ARGLESS_LINES[name]?.line !== body) {
          problems.push(
            `${makefileAt(line)}: the "${name}" target's command line must take \`${OWN_ARGS}\`, ` +
              "unquoted and as words of their own, joined to no other text and after no " +
              "redirection, on a line with no `#` comment, or the shell would drop the ARGS a " +
              "person gives it, or join them (ARGLESS_LINES in scripts/check-standards.ts lists " +
              "the lines that may not take them).",
          );
        }
        command = command === undefined ? body : `${command} && ${body}`;
      }
      continue;
    }
    // A recipe ends at a blank line or a comment, so no line far below a target joins its recipe.
    close();
    if (raw.trim() === "" || raw.trimStart().startsWith("#")) continue;
    if (MAKEFILE_SETTINGS.includes(raw)) {
      settings.add(raw);
      continue;
    }
    const phonyNames = /^\.PHONY:((?: +[a-z][a-z0-9-]*)+)$/.exec(raw);
    if (phonyNames !== null) {
      for (const name of (phonyNames[1] ?? "").trim().split(/ +/)) phony.add(name);
      continue;
    }
    const rule = /^([a-z][a-z0-9-]*):(?![:=])(.*)$/.exec(raw);
    if (rule === null) {
      problems.push(
        `${makefileAt(line)}: make reads \`${raw.trim()}\`, and scripts/check-standards.ts doesn't: the ` +
          "Makefile holds its settings, .PHONY lines and targets alone.",
      );
      continue;
    }
    const [, name = "", rest = ""] = rule;
    const doc = /^\s*## (.+)$/.exec(rest)?.[1]?.trim();
    if (doc === undefined && rest.trim() !== "") {
      problems.push(
        `${makefileAt(line)}: the "${name}" target names prerequisites; its deps go in its recipe, a ` +
          "`$(MAKE) <dep>` line each, so they run in order under `make -j` and get none of its ARGS.",
      );
    }
    if (targets.has(name))
      problems.push(`${makefileAt(line)}: the "${name}" target is defined twice.`);
    current = { name, line, doc };
    deps = [];
    parallel = false;
    command = undefined;
    recipeLines = 0;
  }
  close();
  for (const setting of MAKEFILE_SETTINGS.filter((s) => !settings.has(s))) {
    problems.push(
      `${MAKEFILE}: needs \`${setting}\` (MAKEFILE_SETTINGS in scripts/check-standards.ts), so ` +
        "ARGS reaches the named target's own command alone.",
    );
  }
  for (const [name, target] of targets) {
    if (!phony.has(name)) {
      problems.push(
        `${makefileAt(target.line)}: the "${name}" target must be .PHONY: make would take a file of its ` +
          "name as up to date and run nothing.",
      );
    }
    for (const dep of target.deps.filter((d) => !targets.has(d))) {
      problems.push(
        `${makefileAt(target.line)}: the "${name}" target runs \`${dep}\`, which is no target.`,
      );
    }
  }
  for (const name of [...phony].filter((n) => !targets.has(n))) {
    problems.push(`${MAKEFILE}: .PHONY names \`${name}\`, which is no target.`);
  }
  return { targets, failures: problems };
}

/** Why `argless` lists a line its target doesn't run, or a target that isn't there. */
export function staleArglessLines(
  targets: ReadonlyMap<string, MakeTarget>,
  argless: typeof ARGLESS_LINES = ARGLESS_LINES,
): string[] {
  return Object.entries(argless)
    .filter(([name, { line }]) => {
      const command = targets.get(name)?.command;
      if (command === undefined) return true;
      const runs = ` && ${command} && `;
      return !runs.includes(` && ${line} && `);
    })
    .map(
      ([name, { line }]) =>
        `scripts/check-standards.ts: ARGLESS_LINES lists \`${line}\` for the "${name}" ` +
        `target, which doesn't run it.`,
    );
}

/** The targets a person or CI may run: those on `make help`'s menu, which have a `##`. */
export function menuTargets(targets: ReadonlyMap<string, MakeTarget>): Set<string> {
  return new Set([...targets].flatMap(([name, { doc }]) => (doc === undefined ? [] : [name])));
}

/** A target's own command as its shell reads it, less the ARGS a person adds. */
const shellCommand = (command: string): string =>
  command
    .replaceAll(` ${OWN_ARGS}`, "")
    .replaceAll(OWN_ARGS, "")
    .replaceAll("$$", "$")
    .replaceAll(/(^|&& )@*(cd \S+ && )?exec /g, "$1$2");

/** Why the Makefile or a package.json's scripts would let a command run unchecked. */
export function makefileFailures(
  paths: readonly string[],
  read: (path: string) => string,
): string[] {
  const out: string[] = [];
  for (const file of paths.filter((p) => OTHER_MAKEFILE.test(p) && p !== MAKEFILE)) {
    out.push(
      `${file}: make would read it, and scripts/check-standards.ts doesn't: the repository's ` +
        `commands are the root ${MAKEFILE}'s targets.`,
    );
  }
  const { targets, failures: unread } = paths.includes(MAKEFILE)
    ? makefileTargets(read(MAKEFILE))
    : {
        targets: new Map<string, MakeTarget>(),
        failures: [`${MAKEFILE} is missing; its targets are the repository's commands.`],
      };
  out.push(...unread);
  for (const [name, { command }] of targets) {
    if (command !== undefined) {
      out.push(
        ...cappedScriptFailures(
          MAKEFILE,
          { [name]: shellCommand(command) },
          "target",
          COUNTED_KILLS_TARGETS,
        ),
      );
    }
  }
  if (targets.get("help")?.command !== HELP_COMMAND || targets.get("help")?.doc === undefined) {
    out.push(
      `${MAKEFILE}: the "help" target, on its own menu, must run \`${HELP_COMMAND}\` (HELP_COMMAND ` +
        "in scripts/check-standards.ts): it lists the targets the docs may name.",
    );
  }
  for (const [name, command] of Object.entries(RUST_GATE_TARGETS)) {
    const target = targets.get(name);
    if (
      target === undefined ||
      target.command !== `exec ${command} ${OWN_ARGS}` ||
      target.deps.length > 0
    ) {
      out.push(
        `${MAKEFILE}: the "${name}" target must run \`exec ${command} ${OWN_ARGS}\` and nothing else ` +
          "(RUST_GATE_TARGETS in scripts/check-standards.ts); a gate's command changes in " +
          "crates/bazhen-xtask/src/gate.rs.",
      );
    }
  }
  for (const [name, steps] of Object.entries(GATE_STEPS)) {
    const named = targets.get(name)?.deps ?? [];
    for (const step of steps.filter((s) => !named.includes(s))) {
      out.push(`${MAKEFILE}: the "${name}" target must run \`${step}\` among its deps.`);
    }
  }
  const checkSteps = targets.get("check")?.deps ?? [];
  const halves = CHECK_HALVES.flatMap((half) => targets.get(half)?.deps ?? []);
  for (const step of checkSteps.filter((s) => s !== CHECK_LEFT_TO_CI && !halves.includes(s))) {
    out.push(
      `${MAKEFILE}: the "check" target runs \`${step}\`, which neither of ` +
        `${CHECK_HALVES.join(" and ")} does, so CI would skip it (CHECK_HALVES in ` +
        "scripts/check-standards.ts).",
    );
  }
  for (const step of halves.filter((s) => !checkSteps.includes(s) || s === CHECK_LEFT_TO_CI)) {
    out.push(
      `${MAKEFILE}: ${CHECK_HALVES.join(" and ")} run \`${step}\` and "check" doesn't, or ` +
        `leaves it to CI's test-rust-all: CI would check what a local check doesn't.`,
    );
  }
  for (const file of paths.filter((p) => fileName(p) === "package.json")) {
    const scripts = packageScripts(read, file);
    const allowed = PACKAGE_SCRIPTS[file] ?? {};
    const names = [...new Set([...Object.keys(scripts), ...Object.keys(allowed)])];
    for (const name of names.filter((n) => scripts[n] !== allowed[n])) {
      out.push(
        allowed[name] === undefined
          ? `${file}: the "${name}" script belongs in a ${MAKEFILE} target: the repository's ` +
              "commands are make's (PACKAGE_SCRIPTS in scripts/check-standards.ts)."
          : `${file}: the "${name}" script must be \`${allowed[name]}\`.`,
      );
    }
  }
  return out;
}

const TOML_HEADER = /^\[\[?[^\]]*\]\]?$/;

/**
 * Scans one line of TOML from where the scan before it left off. Returns the line with its comment
 * cut and trimmed, how many brackets are open outside strings, and the quote of a multi-line
 * string still open (`"""` or `'''`), or "". A `#` starts a comment only outside a string.
 *
 * @throws on a one-line string left open at the end of its line, which no valid TOML has: carried
 *   on, it would join every later line into one entry and hide the tables there.
 */
function tomlScan(
  line: string,
  depth: number,
  quote: string,
): { code: string; depth: number; quote: string } {
  let end = line.length;
  for (let i = 0; i < line.length; i++) {
    const c = line[i];
    if (quote !== "") {
      if (c === "\\" && quote.startsWith('"')) i++;
      else if (line.startsWith(quote, i)) {
        i += quote.length - 1;
        quote = "";
      }
    } else if (c === "#") {
      end = i;
      break;
    } else if (line.startsWith('"""', i) || line.startsWith("'''", i)) {
      quote = line.slice(i, i + 3);
      i += 2;
    } else if (c === '"' || c === "'") quote = c;
    else if (c === "[" || c === "{") depth++;
    else if (c === "]" || c === "}") depth--;
  }
  if (quote === '"' || quote === "'") {
    throw new Error(`TOML: a string left open at the end of the line \`${line.trim()}\``);
  }
  return { code: line.slice(0, end).trim(), depth, quote };
}

/**
 * TOML's lines with comments and blank lines dropped, each trimmed, and an entry the formatter
 * wrapped across lines (a long inline table or array) joined back into one. Comments and brackets
 * are found outside strings only, and a table header always starts afresh, so no entry left open
 * can swallow the tables after it.
 */
function tomlLines(text: string): string[] {
  const lines: string[] = [];
  let entry = "";
  let scan = { depth: 0, quote: "" };
  const flush = () => {
    if (entry !== "") lines.push(entry);
    entry = "";
    scan = { depth: 0, quote: "" };
  };
  for (const line of text.split(/\r?\n/)) {
    const inString = scan.quote !== "";
    const next = tomlScan(line, scan.depth, scan.quote);
    if (next.code === "") continue;
    if (!inString && TOML_HEADER.test(next.code)) {
      flush();
      lines.push(next.code);
      continue;
    }
    entry = entry === "" ? next.code : `${entry} ${next.code}`;
    scan = { depth: next.depth, quote: next.quote };
    if (scan.depth <= 0 && scan.quote === "") flush();
  }
  flush();
  return lines;
}

/** Each table's lines, by its header; the lines before any header are under "". */
export function tomlTables(text: string): Map<string, string[]> {
  const tables = new Map<string, string[]>([["", []]]);
  let current: string[] = tables.get("") ?? [];
  for (const line of tomlLines(text)) {
    if (TOML_HEADER.test(line)) {
      current = tables.get(line) ?? [];
      tables.set(line, current);
    } else current.push(line);
  }
  return tables;
}

const DEPENDENCY_TABLE = /^\[(?:target\..+\.)?(?:dev-|build-)?dependencies\]$/;

/** Why a member manifest's dependencies don't all come from `[workspace.dependencies]`. */
export function memberDependencyFailures(manifest: string, text: string): string[] {
  const out: string[] = [];
  for (const [header, lines] of tomlTables(text)) {
    if (/^\[(?:target\..+\.)?(?:dev-|build-)?dependencies\./.test(header)) {
      out.push(`${manifest}: ${header} must be an entry \`{ workspace = true }\` instead.`);
    }
    if (!DEPENDENCY_TABLE.test(header)) continue;
    for (const line of lines) {
      const inherited =
        /^[\w-]+\s*=\s*\{\s*workspace\s*=\s*true\s*(?:,\s*features\s*=\s*\[[^\]]*\]\s*)?(?:,\s*optional\s*=\s*true\s*)?\}$/.test(
          line,
        ) || /^[\w-]+\.workspace\s*=\s*true$/.test(line);
      if (!inherited) {
        out.push(
          `${manifest}: \`${line}\` must be \`{ workspace = true }\`, its version pinned in the ` +
            "root Cargo.toml's [workspace.dependencies] (docs/standards/rust.md § Dependencies).",
        );
      }
    }
  }
  return out;
}

/** A target in `cargo metadata`'s report, as far as the checks read it. */
export type CargoTarget = {
  kind: string[];
  name: string;
  src_path: string;
  test: boolean;
  "required-features"?: string[];
};
/** A dependency in `cargo metadata`'s report. */
export type CargoDependency = { name: string; req: string; kind: string | null; path?: string };
/** The parts of `cargo metadata --no-deps --format-version 1` the checks read. */
export type CargoMetadata = {
  workspace_root: string;
  packages: {
    name: string;
    manifest_path: string;
    targets: CargoTarget[];
    dependencies: CargoDependency[];
  }[];
};

// Where Cargo looks for each kind of target by default, relative to the crate: the only places
// a target may be, so the scan reads every one.
const TARGET_PLACES: Record<string, RegExp> = {
  lib: /^src\/lib\.rs$/,
  bin: /^src\/(?:main\.rs|bin\/[\w-]+\.rs|bin\/[\w-]+\/main\.rs)$/,
  test: /^tests\/(?:[\w-]+\.rs|[\w-]+\/main\.rs)$/,
  bench: /^benches\/(?:[\w-]+\.rs|[\w-]+\/main\.rs)$/,
  example: /^examples\/(?:[\w-]+\.rs|[\w-]+\/main\.rs)$/,
};
const TARGET_FILE =
  /^crates\/[^/]+\/(src\/(?:lib|main)\.rs|src\/bin\/[^/]+\.rs|src\/bin\/[^/]+\/main\.rs|(?:tests|benches|examples)\/[^/]+\.rs|(?:tests|benches|examples)\/[^/]+\/main\.rs)$/;

/**
 * Why the workspace Cargo reports doesn't build what the checks read: every crate in crates/ a
 * member; every target of a kind the gates build, at Cargo's default place, run by the tests and
 * needing no feature; no build script or proc macro; every file at a default place a target; and
 * every dependency an exact version, or a path to a crate of ours. Read from Cargo itself, so no
 * spelling of a manifest can say one thing to the scan and another to Cargo.
 */
export function metadataFailures(meta: CargoMetadata, paths: string[]): string[] {
  const out: string[] = [];
  const top = meta.workspace_root.replace(/\/?$/, "/");
  const rel = (path: string) => (path.startsWith(top) ? path.slice(top.length) : path);
  const sources = new Set<string>();
  const members = new Set(meta.packages.map((p) => rel(p.manifest_path)));
  for (const manifest of paths.filter((p) => /^crates\/[^/]+\/Cargo\.toml$/.test(p))) {
    if (!members.has(manifest)) {
      out.push(`${manifest}: isn't a member of the root workspace, so no gate builds it.`);
    }
  }
  for (const pkg of meta.packages) {
    const dir = rel(pkg.manifest_path).replace(/Cargo\.toml$/, "");
    for (const t of pkg.targets) {
      const src = rel(t.src_path);
      sources.add(src);
      const [kind = ""] = t.kind;
      const place = TARGET_PLACES[kind];
      if (place === undefined || t.kind.length !== 1) {
        out.push(
          `${dir}: target ${t.name} is a ${t.kind.join("/")}. A build script or proc macro of ` +
            "ours could change what is compiled, or emit code no check reads.",
        );
      } else if (!src.startsWith(dir) || !place.test(src.slice(dir.length))) {
        out.push(
          `${dir}: target ${t.name} is built from ${src}. Keep each target where Cargo looks by ` +
            "default (src/lib.rs, src/main.rs, src/bin/, tests/), where the checks read it.",
        );
      } else if (
        (["lib", "bin", "test"].includes(kind) && !t.test) ||
        (t["required-features"] ?? []).length > 0
      ) {
        out.push(
          `${dir}: target ${t.name} is left out of the tests or needs a feature. Every target ` +
            "builds and runs its tests.",
        );
      }
    }
    for (const dep of pkg.dependencies) {
      const ours = dep.path !== undefined && /^crates\/[^/]+\/?$/.test(rel(dep.path) + "/");
      if (dep.kind === "build") {
        out.push(
          `${dir}: ${dep.name} is a build dependency, and a crate here has no build script.`,
        );
      } else if (!ours && !dep.req.startsWith("=")) {
        out.push(
          `${dir}: ${dep.name} is \`${dep.req}\`. A dependency is pinned exactly in ` +
            "[workspace.dependencies], or is a crate of ours in crates/.",
        );
      }
    }
  }
  for (const file of paths.filter((p) => TARGET_FILE.test(p) && !sources.has(p))) {
    out.push(`${file}: is where Cargo looks for a target, but no target builds it.`);
  }
  return out;
}

export const HEAVY_CRATES = STANDARDS_LISTS.HEAVY_CRATES;

const HEAVY_ALLOWED = STANDARDS_LISTS.HEAVY_ALLOWED;

/** Each package's dependencies, by name, as Cargo.lock records them. */
export function lockGraph(lock: string): Map<string, string[]> {
  const graph = new Map<string, string[]>();
  for (const block of lock.split(/^\[\[package\]\]$/m).slice(1)) {
    const name = /^name = "([^"]+)"$/m.exec(block)?.[1];
    if (name === undefined) continue;
    const list = /^dependencies = \[([^\]]*)\]/m.exec(block)?.[1] ?? "";
    // An entry is `"name"`, or `"name version"` where two versions are locked.
    const deps = [...list.matchAll(/"([^"\s]+)[^"]*"/g)].flatMap((m) => (m[1] ? [m[1]] : []));
    graph.set(name, [...(graph.get(name) ?? []), ...deps]);
  }
  return graph;
}

/**
 * Where a member reaches a crate in HEAVY_CRATES through what it builds, and isn't listed in
 * `allowed`, each with the chain that gets there, and an entry of `allowed` that is stale. A
 * member's own edges come from `cargo metadata`, so dev-dependencies, which only its tests build,
 * don't count, and anything else does; past the first crate that isn't ours, from Cargo.lock.
 */
export function heavyDependencyFailures(
  meta: CargoMetadata,
  lock: string,
  allowed: Record<string, string>,
  heavy: readonly string[] = HEAVY_CRATES,
): string[] {
  const third = lockGraph(lock);
  const members = new Map(
    meta.packages.map((p) => [
      p.name,
      p.dependencies.filter((d) => d.kind !== "dev").map((d) => d.name),
    ]),
  );
  const edges = (name: string) => members.get(name) ?? third.get(name) ?? [];
  const chains = (start: string) => {
    const via = new Map<string, string>();
    const queue = [start];
    for (let name = queue.shift(); name !== undefined; name = queue.shift()) {
      for (const next of edges(name)) {
        if (next === start || via.has(next)) continue;
        via.set(next, name);
        queue.push(next);
      }
    }
    const chain = (end: string) => {
      const path = [end];
      for (let at = via.get(end); at !== undefined; at = via.get(at)) path.unshift(at);
      return path.join(" → ");
    };
    return heavy.filter((h) => via.has(h)).map(chain);
  };
  const out: string[] = [];
  for (const name of members.keys()) {
    const reached = chains(name);
    if (Object.hasOwn(allowed, name)) {
      if (reached.length === 0) {
        out.push(
          `standards/crates.toml: HEAVY_ALLOWED lists ${name}, which reaches none of ` +
            "HEAVY_CRATES; remove it.",
        );
      }
      continue;
    }
    for (const chain of reached) {
      out.push(
        `${name}: builds ${chain}. The CLI, the hook and the crates they share start on every ` +
          "call, so they take no async runtime, HTTP stack or SQLite; a crate that needs one goes " +
          "in HEAVY_ALLOWED in standards/crates.toml, with why (docs/standards/rust.md § Crates).",
      );
    }
  }
  for (const name of Object.keys(allowed).filter((n) => !members.has(n))) {
    out.push(`standards/crates.toml: HEAVY_ALLOWED lists missing ${name}.`);
  }
  return out;
}

/**
 * Why a member manifest gives a test target a harness of its own, which could run nothing, or
 * holds an escape: a quoted key can spell `harness` with escapes (`"\u0068arness"`) that no text
 * check reads as the word, so a member manifest has none.
 */
export function harnessFailures(manifest: string, text: string): string[] {
  if (text.includes("\\")) {
    return [
      `${manifest}: holds a \\ escape, which can spell a key the checks don't read as itself. ` +
        "Write every key and value out plainly.",
    ];
  }
  // A bare key may hold `-`, so `bazhen-harness = …`, a dependency, is a key of its own.
  return /(?<![\w-])["']?harness["']?\s*=/.test(text)
    ? [`${manifest}: sets a test harness. Tests run under libtest, which nextest drives.`]
    : [];
}

/** Why the root manifest's lints or pinned dependencies are not what the standard says. */
export function rootManifestFailures(text: string): string[] {
  const out: string[] = [];
  const tables = tomlTables(text);
  for (const [header, lines] of tables) {
    const pinned = ROOT_TABLES[header];
    if (pinned !== undefined && lines.join("\n") !== pinned.join("\n")) {
      out.push(`Cargo.toml: ${header} differs from ROOT_TABLES in scripts/check-standards.ts.`);
    } else if (
      pinned === undefined &&
      header !== "[workspace.dependencies]" &&
      !header.startsWith("[workspace.lints") &&
      (header !== "" || lines.length > 0)
    ) {
      out.push(
        `Cargo.toml: ${header || lines[0]} isn't one of the root manifest's tables. Patches, ` +
          "excluded crates and other profiles change what the gates build; they aren't used here.",
      );
    }
  }
  for (const header of Object.keys(ROOT_TABLES).filter((h) => !tables.has(h))) {
    out.push(`Cargo.toml: ${header} is missing (ROOT_TABLES in scripts/check-standards.ts).`);
  }
  const lints = [...tables]
    .filter(([header]) => header.startsWith("[workspace.lints"))
    .flatMap(([header, lines]) => [header, ...lines]);
  if (lints.join("\n") !== WORKSPACE_LINTS.join("\n")) {
    out.push(
      "Cargo.toml: [workspace.lints] differs from WORKSPACE_LINTS in scripts/check-standards.ts. " +
        "A lint level changes in both, with docs/standards/rust.md, in one commit that says why.",
    );
  }
  for (const line of tables.get("[workspace.dependencies]") ?? []) {
    const version = /^[\w-]+\s*=\s*(?:"([^"]*)"|\{.*\bversion\s*=\s*"([^"]*)".*\})$/.exec(line);
    const path = /^([\w-]+)\s*=\s*\{(?!.*\bversion\b).*\bpath\s*=\s*"crates\/\1".*\}$/.test(line);
    if (!path && !(version?.[1] ?? version?.[2] ?? "").startsWith("=")) {
      out.push(
        `Cargo.toml: \`${line}\` must pin an exact version (\`"=x.y.z"\`) or be a path to a ` +
          'crate of ours (`path = "crates/<name>"`).',
      );
    }
  }
  return out;
}

const fileName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

const HARNESS_CRATES = STANDARDS_LISTS.HARNESS_CRATES;

const HARNESS_VOCABULARY = STANDARDS_LISTS.HARNESS_VOCABULARY;

const HARNESS_NAMED = STANDARDS_LISTS.HARNESS_NAMED;

/**
 * Where bazhen-daemon's product code reaches `bazhen_harness::compiled`: by its path, a `use`
 * that names it, or a bare `compiled(..)` call in a file that glob-imports the crate. `compiled`
 * holds every adapter the build has, served or not, so its tests and fuzz targets can drive one;
 * the daemon serves what `production` gives it, so an adapter isn't reached by a user before it
 * is served. The daemon's tests may call it. An accepted gap: a crate imported by another name
 * (`use bazhen_harness as h;` then `h::compiled`) isn't seen.
 */
export function compiledFailures(paths: string[], read: (path: string) => string): string[] {
  const sources = paths.filter((p) => /^crates\/bazhen-daemon\/src\/.+\.rs$/.test(p));
  const testOnly = testModuleFiles(sources, read);
  const out: string[] = [];
  for (const file of sources.filter((p) => !testOnly.has(p))) {
    const product = withoutTests(rustCode(read(file)));
    const named = product.matchAll(/\bbazhen_harness\s*::\s*(?:compiled\b|\{[^;]*\bcompiled\b)/g);
    // A glob brings it in unnamed, so each call by the bare name may be it.
    const globbed = /\bbazhen_harness\s*::\s*(?:\*|\{[^;]*\*)/.test(product)
      ? product.matchAll(/(?<![\w:.]\s*|\bfn\s+)\bcompiled\s*\(/g)
      : [];
    for (const m of [...named, ...globbed]) {
      out.push(
        `${file}:${product.slice(0, m.index).split("\n").length}: the daemon serves the ` +
          "harnesses bazhen_harness::production gives it; compiled holds adapters it doesn't " +
          "serve yet, so only its tests may call it.",
      );
    }
  }
  return out;
}

/**
 * The names in a Rust file's product code that name a harness, once as an identifier and once in
 * a string literal, each with its first line.
 */
function harnessNames(source: string): { name: string; line: number; literal: boolean }[] {
  const strings: string[] = [];
  const code = rustCode(source, strings);
  const product = withoutTests(code);
  const out = new Map<string, { name: string; line: number; literal: boolean }>();
  let n = 0;
  for (const m of code.matchAll(/""|[A-Za-z_]\w*/g)) {
    const literal = m[0] === '""';
    const text = literal ? (strings[n++] ?? "") : m[0];
    if (product.slice(m.index, m.index + m[0].length) !== m[0]) continue;
    const names = literal ? text.match(/[\w-]*(?:codex|claude)[\w-]*/gi) : [text];
    for (const name of names ?? []) {
      const key = `${literal ? '"' : ""}${name}`;
      if (!/codex|claude/i.test(name) || out.has(key)) continue;
      out.set(key, { name, line: code.slice(0, m.index).split("\n").length, literal });
    }
  }
  return [...out.values()];
}

/** A found name as a HARNESS_NAMED entry lists it: a string's word with a leading `"`. */
const entryName = (n: { name: string; literal: boolean }) => `${n.literal ? '"' : ""}${n.name}`;

/**
 * Why a harness-blind crate's product code names a harness: by a name its file's HARNESS_NAMED
 * entry doesn't list, as `HarnessId::Codex`, `"claude-code"` or `as_codex` do, where the name
 * isn't the protocol's own vocabulary. Each entry is held both ways: a name it lists that the
 * file no longer holds, a file missing, or one in a crate free to name harnesses, fails too.
 * Comments, test code and test-only modules are not read. `concat!`, `format!` and indexing
 * `HarnessId::ALL` can still spell a harness, and so can branching on a free name, as
 * `if sign == ReadySign::CodexTitle` does: accepted gaps.
 */
export function harnessNameFailures(
  paths: string[],
  read: (path: string) => string,
  crates: Record<string, string>,
  vocabulary: Record<string, { free: boolean; why: string }>,
  named: Record<string, { names: readonly string[]; why: string }>,
): string[] {
  const out: string[] = [];
  const sources = paths.filter((p) => /^crates\/[^/]+\/src\/.+\.rs$/.test(p));
  const testOnly = testModuleFiles(sources, read);
  const product = sources.filter((p) => !testOnly.has(p));
  const free = (file: string) => (file.split("/")[1] ?? "") in crates;
  const protocol = new Set(
    product
      .filter((p) => p.startsWith("crates/bazhen-protocol/"))
      .flatMap((p) =>
        harnessNames(read(p))
          .filter((n) => !n.literal)
          .map((n) => n.name),
      ),
  );
  for (const name of protocol) {
    if (!(name in vocabulary)) {
      out.push(
        `standards/crates.toml: bazhen-protocol names ${name}, which HARNESS_VOCABULARY ` +
          "doesn't list. List it, free only if harness-blind code may name it, with why.",
      );
    }
  }
  for (const name of Object.keys(vocabulary).filter((n) => !protocol.has(n))) {
    out.push(
      `standards/crates.toml: HARNESS_VOCABULARY lists ${name}, which bazhen-protocol's ` +
        "product code doesn't name. Drop it.",
    );
  }
  for (const file of product.filter((p) => !free(p))) {
    const listed = new Set(named[file]?.names ?? []);
    const found = harnessNames(read(file));
    for (const { name, line, literal } of found) {
      if (listed.has(entryName({ name, literal }))) continue;
      if (!literal && vocabulary[name]?.free === true) continue;
      out.push(
        `${file}:${line}: names a harness (\`${literal ? `"${name}"` : name}\`). Code outside the crates in ` +
          "HARNESS_CRATES asks the harness's adapter, or reads its capabilities; a name it " +
          "must hold goes in its file's HARNESS_NAMED entry in standards/crates.toml, with why.",
      );
    }
    for (const name of listed) {
      if (!found.some((n) => entryName(n) === name)) {
        out.push(
          `standards/crates.toml: HARNESS_NAMED lists ${name} for ${file}, which no longer ` +
            "holds it. Drop the name.",
        );
      }
    }
  }
  for (const crate of Object.keys(crates)) {
    if (!paths.some((p) => p.startsWith(`crates/${crate}/`))) {
      out.push(`standards/crates.toml: HARNESS_CRATES lists missing ${crate}.`);
    }
  }
  for (const file of Object.keys(named)) {
    if (!product.includes(file)) {
      out.push(`standards/crates.toml: HARNESS_NAMED lists ${file}, which isn't product code.`);
    } else if (free(file)) {
      out.push(
        `standards/crates.toml: HARNESS_NAMED lists ${file}, whose crate HARNESS_CRATES ` +
          "frees already.",
      );
    }
  }
  return out;
}

/**
 * The Rust rules' failures for a repository holding `paths`, read with `read`: crates only in
 * crates/, each taking the workspace lints and its dependencies from the workspace; the lint
 * configuration as the standard says, with nothing beside it to loosen it; and no source that
 * suppresses a lint or builds an attribute a scan can't read.
 */
export function rustFailures(
  paths: string[],
  read: (path: string) => string,
  unsafeModules: Record<string, string>,
  options: {
    metadata?: CargoMetadata;
    macroModules?: Record<string, string>;
    fuzzed?: Record<string, string>;
    notDecoders?: Record<string, string>;
    publicByteFields?: Record<string, string>;
    foreignMacros?: Record<string, ForeignMacro>;
    heavyAllowed?: Record<string, string>;
    harnessCrates?: Record<string, string>;
    harnessVocabulary?: Record<string, { free: boolean; why: string }>;
    harnessNamed?: Record<string, { names: readonly string[]; why: string }>;
  } = {},
): string[] {
  const out: string[] = [];
  for (const manifest of paths.filter((p) => fileName(p) === "Cargo.toml")) {
    if (manifest === "Cargo.toml") {
      out.push(...rootManifestFailures(read(manifest)));
    } else if (/^crates\/[^/]+\/fuzz\/Cargo\.toml$/.test(manifest)) {
      out.push(...fuzzManifestFailures(manifest, read(manifest)));
    } else if (!/^crates\/[^/]+\/Cargo\.toml$/.test(manifest)) {
      out.push(`${manifest}: a crate lives in crates/<name>/, as a member of the root workspace.`);
    } else {
      if (!inheritsWorkspaceLints(read(manifest))) {
        out.push(
          `${manifest}: needs \`[lints]\` with \`workspace = true\`, so the workspace lints apply.`,
        );
      }
      out.push(...memberDependencyFailures(manifest, read(manifest)));
      out.push(...harnessFailures(manifest, read(manifest)));
    }
  }
  for (const file of paths.filter((p) => p.endsWith(".rs"))) {
    if (!file.startsWith("crates/")) {
      out.push(`${file}: Rust source lives in a crate under crates/, where the checks read it.`);
      continue;
    }
    out.push(...attributeFailures(file, read(file), unsafeModules));
    out.push(...macroFailures(file, read(file), options.macroModules ?? {}));
  }
  if (options.metadata !== undefined) {
    out.push(...metadataFailures(options.metadata, paths));
    if (paths.includes("Cargo.lock")) {
      const lock = read("Cargo.lock");
      out.push(...heavyDependencyFailures(options.metadata, lock, options.heavyAllowed ?? {}));
    } else out.push("Cargo.lock is missing; the gates build with --locked.");
  }
  for (const file of Object.keys(options.macroModules ?? {}).filter((f) => !paths.includes(f))) {
    out.push(`standards/crates.toml: MACRO_MODULES lists missing ${file}.`);
  }
  for (const file of Object.keys(unsafeModules)) {
    if (paths.includes(file)) out.push(...unsafeModuleFailures(file, read(file)));
    else out.push(`standards/crates.toml: UNSAFE_MODULES lists missing ${file}.`);
  }
  for (const file of paths) {
    const base = fileName(file);
    if (/(^|\/)\.cargo\/config(\.toml)?$/.test(file) && file !== ".cargo/config.toml") {
      out.push(
        `${file}: cargo config can pass flags that turn lints off; the root .cargo/config.toml ` +
          "is the only one.",
      );
    } else if (["clippy.toml", ".clippy.toml"].includes(base) && file !== "clippy.toml") {
      out.push(`${file}: clippy reads only the root clippy.toml here.`);
    } else if (["rustfmt.toml", ".rustfmt.toml"].includes(base)) {
      out.push(`${file}: rustfmt runs with its defaults (docs/standards/rust.md § Formatting).`);
    } else if (/^rust-toolchain(\.toml)?$/.test(base) && file !== "rust-toolchain.toml") {
      out.push(`${file}: the root rust-toolchain.toml is the one toolchain pin.`);
    } else if (/(^|\/)\.config\/nextest\.toml$/.test(file) && file !== ".config/nextest.toml") {
      out.push(`${file}: nextest reads only the root .config/nextest.toml, NEXTEST_CONFIG.`);
    } else if (["deny.toml", ".deny.toml"].includes(base) && file !== "deny.toml") {
      out.push(`${file}: cargo-deny reads only the root deny.toml here.`);
    }
    if (!file.endsWith(".md") && !(file in RUST_FLAG_EXEMPT)) {
      const flag = LINT_FLAG.exec(read(file));
      if (flag !== null) {
        out.push(
          `${file}: names \`${flag[0]}\`, which can switch the Rust lints off. The gates run ` +
            "through `cargo xtask gate`, which removes it; a file that must set it goes in " +
            "RUST_FLAG_EXEMPT in standards/crates.toml, with why.",
        );
      }
    }
  }
  for (const file of Object.keys(RUST_FLAG_EXEMPT).filter((f) => !paths.includes(f))) {
    out.push(`standards/crates.toml: RUST_FLAG_EXEMPT lists missing ${file}.`);
  }
  const pinned = (file: string, lines: string[], name: string) => {
    if (!paths.includes(file)) out.push(`${file} is missing; the Rust gates need it.`);
    else if (tomlLines(read(file)).join("\n") !== lines.join("\n")) {
      out.push(`${file}: differs from ${name} in scripts/check-standards.ts.`);
    }
  };
  pinned("deny.toml", DENY_CONFIG, "DENY_CONFIG");
  pinned("rust-toolchain.toml", TOOLCHAIN_CONFIG, "TOOLCHAIN_CONFIG");
  pinned("clippy.toml", CLIPPY_CONFIG, "CLIPPY_CONFIG");
  pinned(".cargo/config.toml", CARGO_CONFIG, "CARGO_CONFIG");
  pinned(".cargo/mutants.toml", MUTANTS_CONFIG, "MUTANTS_CONFIG");
  pinned(".config/nextest.toml", NEXTEST_CONFIG, "NEXTEST_CONFIG");
  if (!paths.includes("scripts/xtask.sh")) {
    out.push("scripts/xtask.sh is missing; the Rust gates need it.");
  } else if (shellLines(read("scripts/xtask.sh")).join("\n") !== XTASK_WRAPPER.join("\n")) {
    out.push("scripts/xtask.sh: differs from XTASK_WRAPPER in scripts/check-standards.ts.");
  }
  out.push(
    ...decoderFailures(
      paths,
      read,
      options.fuzzed ?? {},
      options.notDecoders ?? {},
      options.publicByteFields ?? {},
      options.foreignMacros ?? {},
    ),
  );
  out.push(
    ...harnessNameFailures(
      paths,
      read,
      options.harnessCrates ?? {},
      options.harnessVocabulary ?? {},
      options.harnessNamed ?? {},
    ),
  );
  out.push(...compiledFailures(paths, read));
  return out;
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

/** The workspace as Cargo reads it, through the Rust gates' clean environment. */
function cargoMetadata(): CargoMetadata | string {
  const run = spawnSync("cargo", ["metadata", "--no-deps", "--format-version", "1", "--locked"], {
    cwd: root,
    env: gateEnv(process.env),
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  if (run.status !== 0) return run.stderr || "cargo metadata failed to run";
  const parsed: unknown = JSON.parse(run.stdout);
  return isCargoMetadata(parsed) ? parsed : "cargo metadata printed a report the checks can't read";
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
const str = (v: unknown) => typeof v === "string";

/** Whether `cargo metadata`'s output has every field the checks read. */
export function isCargoMetadata(value: unknown): value is CargoMetadata {
  return (
    isRecord(value) &&
    str(value.workspace_root) &&
    Array.isArray(value.packages) &&
    value.packages.every(
      (p) =>
        isRecord(p) &&
        str(p.name) &&
        str(p.manifest_path) &&
        Array.isArray(p.targets) &&
        p.targets.every(
          (t) =>
            isRecord(t) &&
            Array.isArray(t.kind) &&
            t.kind.every(str) &&
            str(t.name) &&
            str(t.src_path) &&
            typeof t.test === "boolean",
        ) &&
        Array.isArray(p.dependencies) &&
        p.dependencies.every(
          (d) => isRecord(d) && str(d.name) && str(d.req) && (d.kind === null || str(d.kind)),
        ),
    )
  );
}

function checkRust(): void {
  const metadata = cargoMetadata();
  if (typeof metadata === "string") {
    failures.push(
      `Cargo.toml: \`cargo metadata\` failed, so the workspace can't be read:\n${metadata}`,
    );
    return;
  }
  failures.push(
    ...rustFailures(repoFiles(), (p) => readFileSync(join(root, p), "utf8"), UNSAFE_MODULES, {
      metadata,
      macroModules: MACRO_MODULES,
      fuzzed: FUZZED_DECODERS,
      notDecoders: NOT_DECODERS,
      foreignMacros: FOREIGN_MACROS,
      publicByteFields: PUBLIC_BYTE_FIELDS,
      heavyAllowed: HEAVY_ALLOWED,
      harnessCrates: HARNESS_CRATES,
      harnessVocabulary: HARNESS_VOCABULARY,
      harnessNamed: HARNESS_NAMED,
    }),
  );
}

/** The index just past the `}` that closes the `{` just before `from`, or the end of `code`. */
function closingBrace(code: string, from: number): number {
  let depth = 1;
  for (let i = from; i < code.length; i++) {
    if (code[i] === "{") depth++;
    else if (code[i] === "}" && --depth === 0) return i + 1;
  }
  return code.length;
}

// What signals processes a test didn't start: a holder, which signals its child's whole
// session when it closes; a child's close or signal; a respawn, which retires the old session; a
// session's sweep, made by an ending, a retirement or a pass over a session's processes; and the
// ledger sweep, which kills holders. A
// send through the guard alone isn't one: off a disposable host, a test build's guard sends
// nothing. An ending signals only through a `Session` it was given, so what is matched is any
// mention of `Session`, however one is made or named, and `Ending::start`, which takes one. Not
// `Ending::new` on its own, which a test gives a stand-in that signals nothing. That `Session` is
// bazhen-holder's, so the mention counts only in a crate that can reach it; another `Session`,
// such as a key's variant, signals nothing.
const HOLDER_BINARY = "CARGO_BIN_EXE_bazhen-holder";
const SIGNALLING_CALL =
  /\.\s*(?:close(?:_step)?|signal|respawn)\s*\(|\bsweep\s*\(|\b(?:pass_among|retire)\s*\(|\bEnding\s*::\s*start\b/;
/**
 * Also the holder's `Session`: named, or as a leader's `session()` gives one to call. A `Session`
 * that a type names, as `Key::Session`, is that type's variant or item: only a module holds the
 * holder's struct. Two gaps are accepted, each written only to dodge the rule: the struct renamed
 * as it is brought in (`use bazhen_holder::Session as Leader;`), and the crate renamed to a name
 * that reads as a type's (`use bazhen_holder as Holder;`, then `Holder::Session::led_by`).
 */
const SIGNALLING_OR_SESSION = new RegExp(
  `${SIGNALLING_CALL.source}|(?<!\\b[A-Z]\\w*\\s*::\\s*)\\bSession\\b|\\bsession\\s*\\(\\s*\\)\\s*\\.`,
);

const HOLDER_CRATE = "crates/bazhen-holder";

/**
 * The workspace crates, by directory, that can name bazhen-holder's `Session`: the holder, and
 * each member that depends on it through a dependency of any kind, dev-dependencies too, however
 * many members deep. Read from Cargo, so a crate that comes to depend on the holder is in it.
 * When the holder itself isn't among them, as when Cargo's workspace root isn't where its
 * manifests are, it says why instead, so a mismatch can't empty the set without a word.
 */
export function holderReachingCrates(meta: CargoMetadata): Set<string> | string {
  const reaches = new Set(["bazhen-holder"]);
  for (let grew = true; grew;) {
    grew = false;
    for (const p of meta.packages) {
      if (!reaches.has(p.name) && p.dependencies.some((d) => reaches.has(d.name))) {
        reaches.add(p.name);
        grew = true;
      }
    }
  }
  const workspace = meta.workspace_root.replace(/\/?$/, "/");
  const crates = new Set(
    meta.packages
      .filter((p) => reaches.has(p.name) && p.manifest_path.startsWith(workspace))
      .map((p) => p.manifest_path.slice(workspace.length).replace(/\/Cargo\.toml$/, "")),
  );
  return crates.has(HOLDER_CRATE)
    ? crates
    : `Cargo.toml: cargo metadata names no bazhen-holder at ${HOLDER_CRATE} under its workspace ` +
        `root ${meta.workspace_root}, so the crates that can reach the holder's Session can't be ` +
        "told and every crate is scanned for it.";
}

/** A Rust test file's test binary: `tests/<name>.rs`, or every file under `tests/<name>/`. */
const testBinary = (file: string) => /^(crates\/[^/]+\/tests\/[^/.]+)/.exec(file)?.[1];

/** Types whose `close()` only stops them giving out more, by their full paths. */
const HARMLESS_CLOSERS = ["tokio::sync::Semaphore", "tokio_util::task::TaskTracker"];

/** Each path a file's `use`s bring in, with the name it is brought in as. */
function usedPaths(code: string): { path: string; as: string }[] {
  return [...code.matchAll(/\buse\s+([^;]+);/g)].flatMap((m) => {
    const text = (m[1] ?? "")
      .replace(/\s+/g, " ")
      .replace(/\s*::\s*/g, "::")
      .trim();
    const group = /^(.*?)::\{(.*)\}$/.exec(text);
    const parts = group === null ? [text] : (group[2] ?? "").split(",").map((part) => part.trim());
    return parts.flatMap((part) => {
      if (part === "" || part === "self") return [];
      const [path = "", alias] = part.split(/ as /);
      const full = (group === null ? path : `${group[1] ?? ""}::${path}`).replace(/^::/, "");
      return [{ path: full, as: alias ?? full.split("::").at(-1) ?? "" }];
    });
  });
}

/**
 * Whether `type`, as `code` writes it, is one of HARMLESS_CLOSERS, alone, borrowed or in an `Arc`:
 * its full path, or its last name where every `use` of that name in the file brings in that path,
 * at least one does, and no item of the file takes the name. Any other type of that name, or a
 * name a glob may bring in, isn't one.
 */
function harmlessType(type: string, code: string): boolean {
  const bare = bareType(type);
  return HARMLESS_CLOSERS.some((path) => {
    if (bare === path) return true;
    const name = path.split("::").at(-1) ?? "";
    if (bare !== name) return false;
    const uses = usedPaths(code);
    const named = uses.filter((u) => u.as === name);
    const globbed = uses.some((u) => u.as === "*" && !/^(?:super|self)\b/.test(u.path));
    const item = new RegExp(`\\b(?:struct|enum|union|trait|type)\\s+${name}\\b`).test(code);
    return named.length > 0 && named.every((u) => u.path === path) && !globbed && !item;
  });
}

/** `type` with a borrow or an `Arc` around it taken off, and its spaces. */
function bareType(type: string): string {
  return type
    .replace(/\s+/g, " ")
    .trim()
    .replace(/^&\s*(?:'\w+\s+)?(?:mut\s+)?/, "")
    .replace(/^(?:(?:::\s*)?std\s*::\s*sync\s*::\s*)?Arc\s*<\s*(.*?)\s*>$/, "$1")
    .replace(/\s*::\s*/g, "::")
    .replace(/^::/, "");
}

/** Whether `code` declares the struct `type` once, with its field `name` one of HARMLESS_CLOSERS. */
function harmlessField(type: string | undefined, name: string, code: string): boolean {
  const structs = [...code.matchAll(new RegExp(`\\bstruct\\s+(?:r#)?${type ?? "\\b"}\\b`, "g"))];
  const item = structs.length === 1 && type !== undefined ? structs[0] : undefined;
  const fields =
    item === undefined
      ? []
      : (structFields(code.slice(item.index, itemEnd(code, item.index)))?.fields ?? []).filter(
          (field) => field.name === name,
        );
  return fields.length === 1 && harmlessType(fields[0]?.type ?? "", code);
}

/** The text up to the first `,`, `;`, `=`, `|`, `{` or unopened bracket outside any brackets. */
function toTopLevelEnd(text: string): string {
  for (let i = 0, depth = 0; i < text.length; i++) {
    const c = text[i] ?? "";
    if ("<([".includes(c)) depth++;
    else if (">)]".includes(c) && !(c === ">" && text[i - 1] === "-") && --depth < 0) {
      return text.slice(0, i);
    } else if (depth === 0 && ",;={|}".includes(c)) return text.slice(0, i);
  }
  return text;
}

/** Whether `value`, as `code` writes it, makes a type `sure` takes: `T::new(`, or in `Arc::new(`. */
function makesHarmless(value: string, sure: (type: string) => boolean): boolean {
  const made =
    /^\s*(?:Arc\s*::\s*new\s*\(\s*)?((?:::\s*)?(?:(?:r#)?\w+\s*::\s*)*?\w+)\s*::\s*new\s*\(/.exec(
      value,
    );
  return made !== null && sure(made[1] ?? "");
}

/**
 * Whether `value`, the rest of a `let` after its `=`, is a call of a function `code` defines once
 * that is declared to return a type `sure` takes, or a tuple holding one as its part `index`:
 * `f(..)` or `f(..).await`, and nothing more, before its `;`.
 */
function returnsHarmless(
  value: string,
  index: number | undefined,
  code: string,
  sure: (type: string) => boolean,
): boolean {
  const call = /^\s*(?:r#)?(\w+)\s*\(/.exec(value);
  if (call === null) return false;
  const after = value.slice(matchingBracket(value, call[0].length - 1) + 1);
  if (!/^\s*(?:\.\s*await\s*)?;/.test(after)) return false;
  const defined = rustFunctions(code).fns.filter((f) => f.fn === call[1]);
  const returns = /->([\s\S]*)$/.exec(defined.length === 1 ? (defined[0]?.sig ?? "") : "")?.[1];
  const type = (returns ?? "").split(/\bwhere\b/)[0]?.trim() ?? "";
  if (index === undefined) return type !== "" && sure(type);
  const parts = /^\(([\s\S]*)\)$/.exec(type)?.[1];
  const part = parts === undefined ? undefined : topLevelParts(parts)[index];
  return part !== undefined && sure(part);
}

/** Where a `let`'s pattern ends, tried from the character before: at a lone `=`, or a `;`. */
const LET_PATTERN_END = /^[\s\S](?:=(?![=>])|;)/;

/**
 * Where in `text` the pattern that starts it ends: at the first `stop` outside any brackets, or
 * at a bracket closing one opened before it. `stop` is tried on each character with the one before
 * it, a space at the start, so it can tell where a word starts.
 */
function patternEnd(text: string, stop: RegExp): number {
  for (let i = 0, depth = 0; i < text.length; i++) {
    const c = text[i] ?? "";
    if (depth === 0 && stop.test((text[i - 1] ?? " ") + text.slice(i, i + 4))) return i;
    if ("([{".includes(c)) depth++;
    else if (")]}".includes(c) && --depth < 0) return i;
  }
  return text.length;
}

/**
 * The spans of `text`, a function from its `fn` with its body from `body` on, where a pattern may
 * bind a name, or a macro may, besides a `let`'s, which `bindingsOf` reads: its signature; each
 * `for`'s pattern, to its `in`; a closure's parameters; each match arm's pattern and guard, to its
 * `=>`; and a macro call's arguments.
 */
function patternRegions(text: string, body: number): [number, number][] {
  const regions: [number, number][] = [[0, body]];
  for (const m of text.matchAll(/\bfor\s+/g)) {
    const at = m.index + m[0].length;
    regions.push([at, at + patternEnd(text.slice(at), /^(?:\Win\b|[\s\S];)/)]);
  }
  // Any pipe may open a closure's parameters, whatever `||` or `|` came before it, so each span
  // from one to the next counts, overlapping.
  for (const m of text.matchAll(/\|(?=([^|]*)\|)/g)) {
    regions.push([m.index, m.index + 1 + (m[1] ?? "").length + 1]);
  }
  for (const m of text.matchAll(/\b(?:r#)?\w+\s*!\s*[([{]/g)) {
    const open = m.index + m[0].length - 1;
    regions.push([open, matchingBracket(text, open)]);
  }
  for (const m of text.matchAll(/\bmatch\b/g)) {
    const scrutinee = m.index + m[0].length;
    const open = scrutinee + patternEnd(text.slice(scrutinee), /^[\s\S]\{/);
    if (text[open] !== "{") continue;
    regions.push(...armPatterns(text, open + 1, matchingBracket(text, open)));
  }
  return regions;
}

/**
 * The spans of a match block's arms, from `start` to `end`, that hold each arm's pattern and guard:
 * from the block's start, or the end of the arm before, to the arm's `=>`.
 */
function armPatterns(text: string, start: number, end: number): [number, number][] {
  const arms: [number, number][] = [];
  let from: number | undefined = start;
  let blockBody = false;
  for (let i = start, depth = 0; i < end; i++) {
    const c = text[i] ?? "";
    if (depth === 0 && from !== undefined && text.startsWith("=>", i)) {
      arms.push([from, i]);
      from = undefined;
      i++;
      blockBody = /^\s*\{/.test(text.slice(i + 1));
    } else if ("([{".includes(c)) depth++;
    else if (")]}".includes(c)) {
      depth--;
      if (depth === 0 && from === undefined && blockBody && c === "}") from = i + 1;
    } else if (depth === 0 && from === undefined && c === ",") {
      from = i + 1;
    }
  }
  return arms;
}

/**
 * Where `text`, a function from its `fn`, binds `name`, each with whether that binding is surely
 * of a type `sure` takes, by default one of HARMLESS_CLOSERS: `name: T`, as a parameter, a `let`
 * or a closure's; `let name = T::new(` or that in an `Arc`; a tuple `let` whose part for `name` is
 * that; either from a call whose function is declared to return one there (`returnsHarmless`).
 * Any other `name:`, and every mention of the name not followed by a `.` or a `(` where a pattern
 * may bind it (`patternRegions`), counts as a binding, unsure. `text` is the function from its `fn`, its body
 * from `body` on.
 */
function bindingsOf(
  name: string,
  text: string,
  body: number,
  code: string,
  sure: (type: string) => boolean = (type) => harmlessType(type, code),
): Map<number, boolean> {
  const sites = new Map<number, boolean>();
  const word = `(?<![\\w.]\\s*)(?:r#)?${name}\\b`;
  for (const m of text.matchAll(new RegExp(`${word}\\s*:(?!:)`, "g"))) {
    const after = text.slice(m.index + m[0].length);
    sites.set(m.index, sure(toTopLevelEnd(after)));
  }
  for (const m of text.matchAll(/\blet\s+/g)) {
    const rest = text.slice(m.index + m[0].length);
    const pattern = rest.slice(0, patternEnd(rest, LET_PATTERN_END));
    const at = m.index + m[0].length;
    const single = new RegExp(`^(?:mut\\s+)?(?:r#)?${name}\\s*$`).exec(pattern);
    if (single !== null) {
      const offset = at + pattern.indexOf(name);
      if (!sites.has(offset)) {
        const value = rest.slice(pattern.length);
        const made = value.slice(1);
        sites.set(
          offset,
          value.startsWith("=") &&
            (makesHarmless(made, sure) || returnsHarmless(made, undefined, code, sure)),
        );
      }
      continue;
    }
    const tupled = /^\(([\s\S]*)\)\s*$/.exec(pattern)?.[1];
    const names = tupled === undefined ? undefined : topLevelParts(tupled);
    const value = rest.slice(pattern.length);
    const tuple = /^=\s*\(/.exec(value);
    for (const found of pattern.matchAll(new RegExp(word, "g"))) {
      const offset = at + found.index;
      if (sites.has(offset)) continue;
      const index = names?.findIndex((n) => new RegExp(`^(?:mut\\s+)?(?:r#)?${name}$`).test(n));
      let surely = false;
      if (index !== undefined && index >= 0 && tuple !== null) {
        const open = pattern.length + tuple[0].length - 1;
        const inner = rest.slice(open + 1, matchingBracket(rest, open));
        const part = topLevelParts(inner)[index];
        surely = part !== undefined && makesHarmless(part, sure);
      } else if (index !== undefined && index >= 0 && value.startsWith("=")) {
        surely = returnsHarmless(value.slice(1), index, code, sure);
      }
      sites.set(offset, surely);
    }
  }
  // Every other mention of it where a pattern may bind it, not followed by a `.` or a `(`, is a
  // binding the scan can't be sure of. Out of those places it is a use.
  const mention = new RegExp(`${word}(?!\\s*[.(])`, "g");
  for (const [start, end] of patternRegions(text, body)) {
    for (const found of text.slice(start, end).matchAll(mention)) {
      if (!sites.has(start + found.index)) sites.set(start + found.index, false);
    }
  }
  return sites;
}

/**
 * `code` with each `close()` of a tokio Semaphore or TaskTracker blanked out, to its length so
 * positions hold: a tracker's only stops it taking tasks, and a semaphore's only refuses more
 * permits, waking those waiting with an error; neither signals anything. Only a close with nothing
 * in its parentheses is one, and only on a binding that is surely one: a name the innermost
 * function around it binds once, as one (`bindingsOf`); `self.<name>`, where the type the
 * function's impl is for is declared once in the file, with that field as one; or
 * `<binding>.<name>`, where the function binds `binding` once, surely as such a type. Anything
 * else, a name bound twice or a field of another type, still counts.
 */
export function withoutHarmlessCloses(code: string): string {
  const { fns } = rustFunctions(code);
  const close = /(?<![\w.]\s*)(?:(?:r#)?(\w+)\s*\.\s*)?(?:r#)?(\w+)\s*\.\s*close\s*\(\s*\)/g;
  return code.replace(close, (call, owner: string | undefined, name: string, at: number) => {
    const f = fns
      .filter((g) => g.m.index < at && at < g.close)
      .toSorted((a, b) => b.m.index - a.m.index)[0];
    if (f === undefined) return call;
    const text = code.slice(f.m.index, f.close);
    const once = (binding: string, sure?: (type: string) => boolean) => {
      const sites = [...bindingsOf(binding, text, f.open - f.m.index, code, sure).values()];
      return sites.length === 1 && sites[0] === true;
    };
    let harmless: boolean;
    if (owner === undefined) harmless = once(name);
    else if (owner === "self") harmless = harmlessField(f.block?.type, name, code);
    else {
      const types = [...code.matchAll(/\bstruct\s+(?:r#)?(\w+)/g)].map((m) => m[1] ?? "");
      harmless = types
        .filter((type) => harmlessField(type, name, code))
        .some((type) => once(owner, (bound) => bareType(bound) === type));
    }
    return harmless ? call.replace(/[^\n]/g, " ") : call;
  });
}

const NON_SIGNALLING_CLOSES = STANDARDS_LISTS.NON_SIGNALLING_CLOSES;

/**
 * `code` of `file` with the closes `listed` passes over blanked out, to their length. Each entry
 * found in `file` goes in `seen`: 1 if its function closed a stream, 0 if it closed none.
 */
function withoutListedCloses(
  file: string,
  code: string,
  listed: Record<string, string>,
  seen: Map<string, number>,
): string {
  let out = code;
  const { fns } = rustFunctions(code);
  for (const key of Object.keys(listed).filter((k) => k.startsWith(`${file}::`))) {
    const path = key.slice(file.length + 2).split("::");
    const fn = path.at(-1);
    const type = path.length > 1 ? path.at(-2) : undefined;
    const found = fns.find((f) => f.fn === fn && f.block?.type === type);
    if (found === undefined) continue;
    const body = out.slice(found.open, found.close);
    const closes = /(?<![\w.]\s*)(?:(?:r#)?\w+\s*\.\s*)*stream\s*\.\s*close\s*\(\s*\)/g;
    const blanked = body.replace(closes, (call) => call.replace(/[^\n]/g, " "));
    seen.set(key, blanked === body ? 0 : 1);
    out = out.slice(0, found.open) + blanked + out.slice(found.close);
  }
  return out;
}

/** Why an entry of `listed` is stale or has no reason, given what the scan saw of each. */
function listedCloseFailures(listed: Record<string, string>, seen: Map<string, number>): string[] {
  return Object.entries(listed).flatMap(([key, reason]) => {
    if (!seen.has(key)) {
      return [
        `standards/signals.toml: ${key} is in NON_SIGNALLING_CLOSES, but no such function exists.`,
      ];
    }
    if (seen.get(key) === 0) {
      return [`standards/signals.toml: ${key} is in NON_SIGNALLING_CLOSES, but closes no stream.`];
    }
    if (reason.trim() === "") {
      return [
        `standards/signals.toml: ${key} is in NON_SIGNALLING_CLOSES with no reason it signals nothing.`,
      ];
    }
    return [];
  });
}

/**
 * Each Rust test that signals processes it didn't start but isn't ignored as doing so: every
 * test of a binary that runs the holder, and any whose own body closes a child or sweeps the
 * ledger. Such a test runs only on a disposable host (docs/standards/testing.md § Hermeticity).
 * A mention of `Session`, or a call on what a `session()` gives, counts only in the crates
 * `holderCrates` names, by directory; with none given, it counts in every crate.
 */
export function unmarkedSignallingTests(
  files: readonly string[],
  read: (file: string) => string,
  nonSignallingCloses: Record<string, string> = {},
  holderCrates?: ReadonlySet<string>,
): string[] {
  const rust = files.filter((f) => /^crates\/.+\.rs$/.test(f) && !f.includes("/fuzz/"));
  const holderBinaries = new Set(
    rust.flatMap((f) => (read(f).includes(HOLDER_BINARY) ? [testBinary(f) ?? ""] : [])),
  );
  holderBinaries.delete("");
  const seen = new Map<string, number>();
  const unmarked = rust.flatMap((file) => {
    const strings: string[] = [];
    const code = withoutListedCloses(
      file,
      withoutHarmlessCloses(rustCode(read(file), strings)),
      nonSignallingCloses,
      seen,
    );
    const wholeBinary = holderBinaries.has(testBinary(file) ?? "");
    const crate = /^crates\/[^/]+/.exec(file)?.[0] ?? "";
    const signalling =
      holderCrates === undefined || holderCrates.has(crate)
        ? SIGNALLING_OR_SESSION
        : SIGNALLING_CALL;
    // A helper in the same file that closes or sweeps makes each test calling it signal too, and
    // so does a const or static whose value names a session. A test's own helpers count however
    // many deep; product code one call deep, since methods are matched by name alone and a
    // generic one, as an ending's `step`, signals only through what it was given.
    // A bodyless function's "body" runs to the `}` closing its trait or extern block: empty.
    const bodyOf = (start: number) => code.slice(start, closingBrace(code, start));
    const product = testBinary(file) === undefined ? withoutTests(code) : "";
    const fns = [...code.matchAll(/\bfn\s+(\w+)/g)].map((m) => ({
      name: m[1] ?? "",
      body: bodyOf(fnBodyStart(code, m.index)),
      test: product[m.index] !== "f",
    }));
    const values = [...code.matchAll(/\b(?:const|static)\s+(\w+)\s*:([^;]*);/g)].flatMap((m) =>
      signalling.test(m[2] ?? "") ? [new RegExp(`\\b${m[1] ?? ""}\\b`)] : [],
    );
    const helpers = new Set<string>();
    const callsHelper = (body: string) =>
      values.some((value) => value.test(body)) ||
      [...helpers].some((name) => new RegExp(`\\b${name}\\s*\\(`).test(body));
    for (const { name, body } of fns) if (signalling.test(body)) helpers.add(name);
    for (let grew = true; grew;) {
      grew = false;
      for (const { name, body, test } of fns) {
        if (test && !helpers.has(name) && callsHelper(body)) {
          helpers.add(name);
          grew = true;
        }
      }
    }
    // A type whose Drop closes or signals, one helper deep, makes each test naming it signal.
    const dropping = [...code.matchAll(/\bimpl\s+Drop\s+for\s+(\w+)[^{]*\{/g)].flatMap((m) => {
      const block = code.slice(m.index, closingBrace(code, m.index + m[0].length));
      return signalling.test(block) || callsHelper(block) ? [m[1] ?? ""] : [];
    });
    // A macro's test body can come from where it is invoked, so a file that closes or sweeps
    // anywhere makes each test its macros generate a signalling one.
    const fileSignals = signalling.test(code);
    const macros = [...code.matchAll(/\bmacro_rules\s*!\s*\w+\s*\{/g)].map((m) => ({
      from: m.index,
      to: closingBrace(code, m.index + m[0].length),
    }));
    const signals = (body: string, at: number) =>
      signalling.test(body) ||
      callsHelper(body) ||
      dropping.some((type) => new RegExp(`\\b${type}\\b`).test(body)) ||
      (fileSignals && macros.some((m) => at >= m.from && at < m.to));
    const out: string[] = [];
    for (const test of code.matchAll(/#\s*\[\s*test\s*\]/g)) {
      const bodyStart = fnBodyStart(code, test.index);
      const body = bodyOf(bodyStart);
      if (!wholeBinary && !signals(body, test.index)) continue;
      const before = code.slice(0, bodyStart);
      const itemStart =
        Math.max(before.lastIndexOf("}", test.index), before.lastIndexOf(";", test.index)) + 1;
      const marked = [...before.slice(itemStart).matchAll(/#\s*\[\s*ignore\s*=\s*""\s*\]/g)].some(
        (m) =>
          strings[(code.slice(0, itemStart + m.index).match(/""/g) ?? []).length] ===
          SIGNALS_IGNORE,
      );
      if (!marked) {
        out.push(
          `${file}:${code.slice(0, test.index).split("\n").length}: this test signals processes it ` +
            `didn't start (${wholeBinary ? "its binary runs the holder" : "it closes a child or sweeps the ledger"}), ` +
            `so it carries #[ignore = "${SIGNALS_IGNORE}"] and starts with ` +
            "`bazhen_test_signal::require_sandbox().unwrap();` (docs/standards/testing.md).",
        );
      }
    }
    return out;
  });
  return [...unmarked, ...listedCloseFailures(nonSignallingCloses, seen)];
}

/** The lines of Rust source that are test code: under `#[cfg(test)]`. */
function testLines(source: string): Set<number> {
  const all = rustCode(source).split("\n");
  const product = withoutTests(rustCode(source)).split("\n");
  return new Set(all.flatMap((line, i) => (line === product[i] ? [] : [i + 1])));
}

/** A dev-dependencies table, plain or a target's, or a crate's own table inside one. */
const devTable = (name: string) => /(?:^|\.)dev-dependencies(?:\.|$)/.test(name);

const PRODUCT_CHOKEPOINTS = new Set(STANDARDS_LISTS.PRODUCT_CHOKEPOINTS);

const TEST_SIGNAL_MANIFEST = "crates/bazhen-test-signal/Cargo.toml";

/**
 * A Rust chokepoint outside the tests' own crate that PRODUCT_CHOKEPOINTS doesn't list, and an
 * entry there that is no chokepoint. Unlisted, a chokepoint is exempt whole, so a test in its
 * `#[cfg(test)]` module could send a raw signal without bazhen_test_signal's checks.
 */
export function productChokepointFailures(
  chokepoints: readonly string[],
  product: ReadonlySet<string>,
): string[] {
  const unlisted = chokepoints.filter(
    (f) => f.endsWith(".rs") && !f.startsWith("crates/bazhen-test-signal/") && !product.has(f),
  );
  return [
    ...unlisted.map(
      (f) =>
        `standards/signals.toml: ${f} is a Rust chokepoint; list it in PRODUCT_CHOKEPOINTS, ` +
        "so its tests send through bazhen_test_signal like any others.",
    ),
    ...[...product]
      .filter((f) => !chokepoints.includes(f))
      .map(
        (f) => `standards/signals.toml: PRODUCT_CHOKEPOINTS lists ${f}, which is no chokepoint.`,
      ),
  ];
}

/**
 * Where a member's manifest takes bazhen-test-signal for anything but its tests. It sends
 * signals to whatever a test names, with checks fit for a test, so no product may link it.
 */
export function testSignalDependencyFailures(manifest: string, text: string): string[] {
  let table = "";
  return text.split("\n").flatMap((line, i) => {
    const header = /^\s*\[([^\]]+)\]/.exec(line);
    if (header !== null) table = (header[1] ?? "").trim().replaceAll(/["']/g, "");
    if (!/\bbazhen-test-signal\b/.test(line) || devTable(table)) return [];
    return [
      `${manifest}:${i + 1}: takes bazhen-test-signal under [${table}]; only [dev-dependencies] ` +
        "may, as it signals whatever a test names (docs/standards/testing.md).",
    ];
  });
}

/**
 * A raw signal call anywhere but a chokepoint (standards/signals.toml), each by file and line,
 * and a chokepoint that no longer exists. A pid there unchecked can end every process the user
 * owns, so each signal goes through code that checks its target.
 */
export function signalChokepointFailures(
  files: readonly string[],
  read: (file: string) => string,
): string[] {
  const out: string[] = [];
  for (const file of files) {
    if (file.includes("node_modules/")) continue;
    // A product chokepoint is exempt in its product code alone: its tests send through the
    // tests' own chokepoint like any others.
    const product = PRODUCT_CHOKEPOINTS.has(file);
    if (Object.hasOwn(SIGNAL_CHOKEPOINTS, file) && !product) continue;
    const text = read(file);
    const tests = file.endsWith(".rs") ? testLines(text) : new Set<number>();
    out.push(...allowedSignalFailures(file, text));
    const calls = rawSignalCalls(file, text);
    for (const { line, call, unread, unfollowed, held } of calls) {
      if (product && !tests.has(line)) {
        if (held !== undefined) {
          out.push(
            `${file}:${line}: ${held === "imported" ? "imports a raw signal" : "takes a raw signal as a value"} ` +
              `(${call}); a chokepoint calls each by its path where it names it, as a name it ` +
              "imports or holds reaches the file's tests (docs/standards/rust.md § Signals).",
          );
        }
        continue;
      }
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
          `${chokepointFor(file, tests.has(line))}, which checks its target ` +
          "(docs/standards/testing.md).",
      );
    }
    if (product) {
      const reaches = chokepointReaches(text).filter(
        (r) => tests.has(r.line) && !calls.some((c) => c.line === r.line),
      );
      for (const { line, call } of reaches) {
        out.push(
          `${file}:${line}: a test in a chokepoint reaches its product code's imports through ` +
            `${call}, which the scan doesn't read; name what it takes, and send through ` +
            "bazhen_test_signal (docs/standards/rust.md § Signals).",
        );
      }
    }
    if (/^crates\/[^/]+\/Cargo\.toml$/.test(file) && file !== TEST_SIGNAL_MANIFEST) {
      out.push(...testSignalDependencyFailures(file, text));
    }
  }
  for (const chokepoint of Object.keys(SIGNAL_CHOKEPOINTS)) {
    if (!files.includes(chokepoint)) {
      out.push(`standards/signals.toml: SIGNAL_CHOKEPOINTS lists missing ${chokepoint}.`);
    }
  }
  return out;
}

/** An ALLOWED_SIGNALS file that no longer exists, whose entries would allow a copy put there. */
export function allowedSignalFileFailures(files: readonly string[]): string[] {
  return Object.keys(ALLOWED_SIGNALS)
    .filter((file) => !files.includes(file))
    .map((file) => `standards/signals.toml: ALLOWED_SIGNALS lists missing ${file}.`);
}

const readRepoFile = (p: string) => readFileSync(join(root, p), "utf8");

function checkSignalChokepoints(): void {
  failures.push(...signalChokepointFailures(repoFiles(), readRepoFile));
  failures.push(...allowedSignalFileFailures(repoFiles()));
  failures.push(...productChokepointFailures(Object.keys(SIGNAL_CHOKEPOINTS), PRODUCT_CHOKEPOINTS));
  // With no report from Cargo, or one that can't say which crates reach the holder, every crate
  // is taken to reach it.
  const metadata = cargoMetadata();
  const reaching = typeof metadata === "string" ? undefined : holderReachingCrates(metadata);
  if (typeof reaching === "string") failures.push(reaching);
  const holderCrates = typeof reaching === "string" ? undefined : reaching;
  failures.push(
    ...unmarkedSignallingTests(repoFiles(), readRepoFile, NON_SIGNALLING_CLOSES, holderCrates),
  );
  failures.push(...cargoManifestFailures(repoFiles(), readRepoFile));
}

/** A workflow's jobs, by name: each `jobs:` entry's lines, up to the next. */
function workflowJobs(text: string): Map<string, string[]> {
  const jobs = new Map<string, string[]>();
  let inJobs = false;
  let current: string[] | undefined;
  for (const line of text.split("\n")) {
    if (/^[^\s#]/.test(line)) {
      inJobs = line.trimEnd() === "jobs:";
      current = undefined;
      continue;
    }
    const job = inJobs ? /^ {2}([\w-]+):\s*$/.exec(line) : null;
    if (job?.[1] !== undefined) {
      current = [];
      jobs.set(job[1], current);
    } else current?.push(line);
  }
  return jobs;
}

/**
 * Why a workflow job's legs would not run each of its test partitions once. A job whose matrix
 * names `partition: <k>/<n>` hands each leg's to `--partition`, which runs that slice alone, so
 * between them its legs must name each of 1..n for one n, once: a leg left out drops its slice
 * of the tests, with every check still green.
 */
export function partitionFailures(file: string, text: string): string[] {
  const out: string[] = [];
  for (const [job, lines] of workflowJobs(text)) {
    const given = lines.flatMap((line) => {
      const m = /^\s+(?:-\s+)?partition:\s*["']?(\d+)\/(\d+)["']?\s*$/.exec(line);
      return m?.[1] === undefined || m[2] === undefined ? [] : [[Number(m[1]), Number(m[2])]];
    });
    const code = lines.filter((line) => !line.trimStart().startsWith("#"));
    const passing = code.filter((line) => line.includes("--partition"));
    const usesPartition = passing.length > 0;
    if (given.length === 0) {
      if (usesPartition) {
        out.push(
          `${file}: job ${job} passes --partition but its matrix names no \`partition: <k>/<n>\`, ` +
            "so nothing shows its legs run every slice.",
        );
      }
      continue;
    }
    // The variables the job sets to the leg's partition, which a step may pass as `$NAME`.
    const carriers = code.flatMap((line) => {
      const m = /^\s+(\w+):\s*\$\{\{\s*matrix\.partition\s*\}\}\s*$/.exec(line);
      return m?.[1] === undefined ? [] : [m[1]];
    });
    const fromMatrix = (line: string) =>
      /\$\{\{\s*matrix\.partition\s*\}\}/.test(line) ||
      carriers.some((name) => new RegExp(`\\$\\{?${name}\\b`).test(line));
    for (const line of passing.filter((l) => !fromMatrix(l))) {
      out.push(
        `${file}: job ${job} passes --partition other than its leg's \`matrix.partition\`: ` +
          `\`${line.trim()}\`, so every leg could run one slice.`,
      );
    }
    const counts = new Set(given.map(([, n]) => n));
    const indexes = given.map(([k]) => k).toSorted((a, b) => (a ?? 0) - (b ?? 0));
    const [count] = counts;
    const whole = Array.from({ length: count ?? 0 }, (_, i) => i + 1);
    if (counts.size !== 1 || indexes.join(",") !== whole.join(",")) {
      out.push(
        `${file}: job ${job}'s legs name the partitions ` +
          `${given.map(([k, n]) => `${k}/${n}`).join(", ")}: they must be 1/n to n/n for one n, ` +
          "each once, or a slice of the tests runs nowhere.",
      );
    }
  }
  return out;
}

function checkWorkflowPartitions(): void {
  for (const file of repoFiles().filter((f) => /^\.github\/workflows\/[^/]+\.ya?ml$/.test(f))) {
    failures.push(...partitionFailures(file, readRepoFile(file)));
  }
}

function checkMakefile(): void {
  failures.push(...makefileFailures(repoFiles(), readRepoFile));
  const { targets } = menu();
  for (const file of repoFiles().filter((f) => NAMES_COMMANDS.test(f))) {
    if (PLANTED_MAKE.has(file)) continue;
    failures.push(...makeNameFailures(file, readRepoFile(file), targets));
  }
  failures.push(...staleArglessLines(makefileTargets(readRepoFile(MAKEFILE)).targets));
}

// Skills live once in .agents/skills (Codex, pi, opencode); .claude/skills links to it.
const SKILLS_DIR = ".agents/skills";
const DESCRIPTION_MAX = 1024;

function skillDocs(): string[] {
  if (!existsSync(join(root, SKILLS_DIR))) return [];
  return readdirSync(join(root, SKILLS_DIR))
    .filter((name) => statSync(join(root, SKILLS_DIR, name)).isDirectory())
    .map((name) => `${SKILLS_DIR}/${name}/SKILL.md`);
}

function checkSkills(named: ReturnType<typeof menu>): void {
  let link = "";
  try {
    link = readlinkSync(join(root, ".claude/skills"));
  } catch {
    // Missing or not a link.
  }
  if (link !== "../.agents/skills") {
    failures.push(
      ".claude/skills must be a symlink to ../.agents/skills (one source for every harness).",
    );
  }
  for (const doc of skillDocs()) {
    const dir = doc.split("/")[2] ?? "";
    if (!existsSync(join(root, doc))) {
      failures.push(`${SKILLS_DIR}/${dir} has no SKILL.md.`);
      continue;
    }
    failures.push(...skillFailures(doc, dir, readFileSync(join(root, doc), "utf8")));
    checkContextFile(doc, named);
  }
}

const PLAIN_SCALAR_START = /^[-?:,[\]{}#&*!|>'"%@`]/;

/**
 * Reads skill frontmatter as one-line `key: value` entries, each value plain, "double-quoted" or
 * 'single-quoted', and reports anything outside that subset. Strict YAML parsers reject some text
 * that lenient ones accept (a plain value holding ": "), and a harness that uses a strict one
 * silently skips the skill, so the check allows only YAML that every parser reads the same way.
 */
function frontmatter(front: string): {
  values: Map<string, string>;
  invalid: Set<string>;
  problems: string[];
} {
  const values = new Map<string, string>();
  const invalid = new Set<string>();
  const problems: string[] = [];
  for (const line of front.split("\n")) {
    if (line.trim() === "" || line.startsWith("#")) continue;
    const entry = /^([\w-]+):(?: +(.*))?$/.exec(line);
    if (!entry) {
      problems.push(
        `"${line}" is not a one-line key: value entry; put each value on its key's line`,
      );
      continue;
    }
    const [, key = "", raw = ""] = entry;
    const value = scalar(raw.trimEnd());
    if (typeof value === "string") {
      if (values.has(key)) problems.push(`${key} appears twice`);
      values.set(key, value);
    } else {
      invalid.add(key);
      problems.push(`${key} ${value.problem}`);
    }
  }
  return { values, invalid, problems };
}

function scalar(raw: string): string | { problem: string } {
  if (raw === "") return { problem: "has no value on its line" };
  if (raw.startsWith('"')) {
    if (!/^"(?:[^"\\]|\\.)*"$/.test(raw)) {
      return { problem: "has a double-quoted value with text after its closing quote" };
    }
    const unparsed = {
      problem: 'has an escape or control character in its "..." value that JSON lacks',
    };
    try {
      const parsed: unknown = JSON.parse(raw);
      return typeof parsed === "string" ? parsed : unparsed;
    } catch {
      return unparsed;
    }
  }
  if (raw.startsWith("'")) {
    if (!/^'(?:[^']|'')*'$/.test(raw)) {
      return { problem: "has a single-quoted value with an unpaired ' inside; write it as ''" };
    }
    return raw.slice(1, -1).replaceAll("''", "'");
  }
  const quote = 'wrap the value in "double quotes"';
  if (PLAIN_SCALAR_START.test(raw)) {
    return { problem: `starts with "${raw[0]}", which YAML reads as syntax; ${quote}` };
  }
  if (/:\s/.test(raw)) {
    return { problem: `holds ": ", which strict YAML parsers reject; ${quote} or reword it` };
  }
  if (raw.endsWith(":")) {
    return { problem: `ends in ":", which strict YAML parsers reject; ${quote} or reword it` };
  }
  if (/\s#/.test(raw)) {
    return { problem: `holds " #", which YAML reads as a comment; ${quote} or reword it` };
  }
  return raw;
}

export function skillFailures(doc: string, dir: string, text: string): string[] {
  const front = /^---\n([\s\S]*?)\n---\n/.exec(text)?.[1] ?? "";
  const { values, invalid, problems } = frontmatter(front);
  const out = problems.map((problem) => `${doc}: frontmatter ${problem}.`);
  const name = values.get("name");
  const description = values.get("description") ?? "";
  if (!invalid.has("name") && (name !== dir || !dir.startsWith("bz-"))) {
    out.push(`${doc}: name must equal its directory and start with "bz-" (got "${name}").`);
  }
  if (invalid.has("description")) return out;
  if (description.length === 0 || description.length > DESCRIPTION_MAX) {
    out.push(`${doc}: description must be 1-${DESCRIPTION_MAX} characters.`);
  }
  if (!description.includes("changing Bazhen's source in this repository")) {
    out.push(
      `${doc}: description must say it applies "when changing Bazhen's source in this ` +
        "repository\", so it doesn't compete with the product's bazhen-* skills.",
    );
  }
  return out;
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
  checkAgentContext,
  () => checkSkills(menu()),
  checkWebTokens,
  checkRust,
  checkMakefile,
  checkWorkflowPartitions,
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
