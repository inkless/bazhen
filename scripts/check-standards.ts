// Repository standards that no linter covers (docs/standards/code.md, testing.md, ui.md), in the
// TypeScript, JavaScript, CSS and HTML alone: Rust, the manifests, the Makefile, the workflows and
// the standards lists' shape are crates/bazhen-standards's. `make check` runs both, this one first;
// every failure names the file and the fix.

import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { join, posix } from "node:path";
import { fileURLToPath } from "node:url";
import { cssDeclarations } from "../packages/web-ui/src/token-sheet.ts";
import { holderMajorFailures } from "./holder-major.ts";
import { isMain } from "./is-main.ts";
import { type Area, MATRIX } from "./lint-config.ts";
import { ringFailures, selectionFailures } from "./selection-marks.ts";
import {
  SIGNAL_CHOKEPOINTS,
  allowedSignalFailures,
  chokepointFor,
  rawSignalCalls,
} from "./signal-paths.ts";
import { STANDARDS_LISTS } from "./standards.ts";
import { WEB_PUBLIC } from "./web-public.ts";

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

/** The web's stories are covered by the gallery's smoke test, which opens every one of them. */
const STORIES_TEST = "tests/e2e/gallery.spec.ts";

/** Where the gallery finds story files: the web app's source and the design system's. */
const STORY_DIRS = ["apps/web/src/", "packages/web-ui/src/"];

/** The test that covers a source file from elsewhere than beside it, if one does. */
export const coveringTest = (
  file: string,
  elsewhere: Readonly<Record<string, string>>,
): string | undefined =>
  elsewhere[file] ??
  (STORY_DIRS.some((dir) => file.startsWith(dir)) && file.endsWith(".stories.tsx")
    ? STORIES_TEST
    : undefined);

function checkSiblingTests(): void {
  const dirs = readdirSync(join(root, "packages"))
    .map((p) => `packages/${p}/src`)
    .concat(readdirSync(join(root, "apps")).map((a) => `apps/${a}/src`))
    .concat(["scripts"]);
  for (const file of dirs.flatMap(sourceFiles)) {
    const covering = coveringTest(file, COVERED_ELSEWHERE);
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

// The web's screens and widgets use only its semantic tokens (docs/standards/ui.md); oxlint doesn't
// read CSS.
const TOKENS_CSS = "packages/web-ui/src/tokens.generated.css";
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
/** The generated tokens, and the code that draws every token from them. */
const TOKEN_FILES = new Set([TOKENS_CSS, "packages/web-ui/src/token-sheet.ts"]);
/**
 * The app icon, which the browser and the OS draw as an image outside any page, where no token
 * resolves. docs/standards/ui.md, under Adding a colour, names the palette steps it holds. A width
 * query in it asks how large the icon is drawn, never how wide the app is.
 */
const ICON_FILES = new Set([`${WEB_PUBLIC}/icon.svg`]);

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
 * Lines of a web file that go around the semantic tokens: a hex colour (`%23` in a data
 * URI too), a colour function, a named colour, a system colour outside forced colours, or a
 * `var()` naming anything but one of `tokens`. CSS is read declaration by declaration; scripts and
 * markup by their string literals and attribute values, so prose and comments don't count, nor does
 * the name of an element a script makes: `mark` is one, and a system colour.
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
    [...text.matchAll(/(["'`])((?:\\.|(?!\1)[^\\])*)\1/g)].some(
      ({ index, 2: literal = "" }) =>
        !text.slice(0, index).endsWith("createElement(") && offTokenLiteral(literal, tokens),
    )
      ? [{ line: i + 1, text: text.trim() }]
      : [],
  );
}

/** A terminal set's scope, which a terminal's view puts on its host. */
const TERMINAL_SCOPE = /\[data-terminal(?![\w-])|\.terminal-host(?![\w-])/;
/** The terminals' own code, which draws in whichever set it is given. */
const TERMINAL_DIR = "apps/web/src/terminal/";

/** The tokens a stylesheet declares only in a terminal set's scope, `[data-terminal="…"]`. */
export function terminalTokens(css: string): Set<string> {
  const declared = cssDeclarations(css).filter((d) => d.property.startsWith("--"));
  const unscoped = new Set(
    declared
      .filter((d) => !d.within.some((block) => block.startsWith("[data-terminal")))
      .map((d) => d.property.slice(2)),
  );
  return new Set(declared.map((d) => d.property.slice(2)).filter((name) => !unscoped.has(name)));
}

/**
 * Lines naming one of `terminal`'s tokens where no terminal set declares it: a CSS declaration
 * outside a block in its scope, or any string literal in a script or markup.
 */
export function terminalTokenStrays(
  source: string,
  kind: "css" | "script",
  terminal: Set<string>,
): { line: number; text: string }[] {
  const names = (value: string) =>
    [...value.matchAll(/var\(\s*--([^\s,)]*)/g)].some(([, n = ""]) => terminal.has(n));
  if (kind === "css") {
    return cssDeclarations(source)
      .filter((d) => names(d.value) && !d.within.some((block) => TERMINAL_SCOPE.test(block)))
      .map((d) => ({ line: d.line, text: `${d.property}: ${d.value}` }));
  }
  return source
    .split("\n")
    .flatMap((text, i) =>
      [...text.matchAll(/(["'`])((?:\\.|(?!\1)[^\\])*)\1/g)].some(([, , literal = ""]) =>
        names(literal),
      )
        ? [{ line: i + 1, text: text.trim() }]
        : [],
    );
}

/**
 * The web's stylesheets, scripts and markup, its app's and its design system's, its tests and its
 * builds left out.
 */
const webFiles = () =>
  [...filesUnder("apps/web"), ...filesUnder("packages/web-ui")]
    .filter((f) => !/\/(node_modules|dist|dist-gallery|dist-types)\//.test(f))
    .filter((f) => /\.(css|tsx?|html|svg)$/.test(f) && !/\.test\.tsx?$/.test(f));

function checkWebTokens(): void {
  const files = webFiles();
  // The tokens, and a layout's own variables a stylesheet declares (`--app-height`), whose values
  // are checked like any other declaration's.
  const tokens = new Set(
    files
      .filter((f) => f.endsWith(".css"))
      .flatMap((f) => [...declaredTokens(readFileSync(join(root, f), "utf8"))]),
  );
  const terminal = terminalTokens(readFileSync(join(root, TOKENS_CSS), "utf8"));
  for (const file of files) {
    if (TOKEN_FILES.has(file) || ICON_FILES.has(file)) continue;
    const source = readFileSync(join(root, file), "utf8");
    const kind = file.endsWith(".css") ? "css" : "script";
    for (const { line, text } of offTokenLines(source, kind, tokens)) {
      failures.push(
        `${file}:${line}: \`${text}\` goes around the semantic tokens; use one ${TOKENS_CSS} ` +
          "defines, adding it to design/tokens/ if none fits (docs/standards/ui.md).",
      );
    }
    if (file.startsWith(TERMINAL_DIR)) continue;
    for (const { line, text } of terminalTokenStrays(source, kind, terminal)) {
      failures.push(
        `${file}:${line}: \`${text}\` names a terminal colour outside the terminal, where no ` +
          "set declares it: each is declared only under [data-terminal], on .terminal-host.",
      );
    }
  }
}

const PRIMITIVES_FILE = "tokens.generated.primitives";
const DESIGN_STORY = /^packages\/web-ui\/src\/[^/]+\.stories\.tsx$/;

/**
 * The web's files that name the generated primitives, the design system's stories aside: a screen
 * or a component that read them could draw a primitive. `sources` are keyed by repository-relative
 * path.
 */
export const primitiveReaders = (sources: Readonly<Record<string, string>>): string[] =>
  Object.entries(sources)
    .filter(([file]) => !DESIGN_STORY.test(file))
    .filter(([, source]) => stripComments(source).includes(PRIMITIVES_FILE))
    .map(
      ([file]) =>
        `${file}: reads ${PRIMITIVES_FILE}.json, which only a story in packages/web-ui/src/ may; ` +
        "use a semantic token (docs/standards/ui.md).",
    );

function checkPrimitives(): void {
  failures.push(...primitiveReaders(sourcesOf(webFiles())));
}

/** Each size class's custom property, and its width in px, from the token stylesheet. */
export function sizeClasses(css: string): Map<string, number> {
  return new Map(
    cssDeclarations(css)
      .filter((d) => d.property.startsWith("--size-class-") && /^\d+px$/.test(d.value))
      .map((d) => [d.property.slice(2), Number.parseInt(d.value, 10)]),
  );
}

/** A parenthesised group holding no quote, and at most one level of parentheses, as `calc(…)`. */
const GROUP = /\((?:[^()"'`]|\([^()"'`]*\))*\)/g;
/** A group comparing the viewport's width, in either syntax. */
const COMPARES_WIDTH = /^\(\s*(?:min-|max-)?width\s*:|\bwidth\s*[<>=]|[<>=]\s*width\b/i;
/** A CSS length, which a comparison in code (`width > 0`, `width = 80`) doesn't have. */
const LENGTH = /\d(?:px|r?em|ch|ex|vw|vh|vmin|vmax|cm|mm|in|pt|pc|q)\b/i;
/** What gives a query a width no number reads: a script's value, a property or a calculation. */
const UNREADABLE = /\$\{|\b(?:var|calc|env|min|max|clamp)\(/i;
/** A line a script holds as a comment: `//`, a block comment's start or its later lines, JSX's. */
const COMMENT_LINE = /^\s*(?:\/\/|\/\*|\*|\{\/\*)/;

/**
 * The width features in `source` that break at no size class's width in px, each by its line,
 * wherever they are written: in a stylesheet's `@media`, or in a script's or markup's string,
 * however the strings around it are quoted. A feature is read by its shape, outside comments. A
 * query can't read a custom property, so its width is a number, and this holds the number to the
 * size classes (docs/standards/ui.md).
 */
export function offClassBreakpoints(
  source: string,
  kind: "css" | "script",
  classes: ReadonlySet<number>,
): { line: number; text: string }[] {
  const text =
    kind === "css"
      ? source.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, " "))
      : source
          .split("\n")
          .map((line) => (COMMENT_LINE.test(line) ? "" : line))
          .join("\n");
  const atClass = (feature: string) => {
    const lengths = [...feature.matchAll(/(\d+(?:\.\d+)?)([a-z%]*)/gi)];
    return (
      !UNREADABLE.test(feature) &&
      lengths.length > 0 &&
      lengths.every(
        ([, n = "", unit = ""]) => unit.toLowerCase() === "px" && classes.has(Number(n)),
      )
    );
  };
  return [...text.matchAll(GROUP)]
    .map((m) => ({
      line: text.slice(0, m.index).split("\n").length,
      text: m[0].replace(/\s+/g, " "),
    }))
    .filter(
      ({ text: feature }) =>
        COMPARES_WIDTH.test(feature) &&
        (LENGTH.test(feature) || UNREADABLE.test(feature)) &&
        !atClass(feature),
    );
}

function checkBreakpoints(): void {
  const classes = sizeClasses(readFileSync(join(root, TOKENS_CSS), "utf8"));
  const widths = new Set(classes.values());
  const named = [...classes]
    .map(([name, px]) => `${name.replace("size-class-", "size-class.")} ${px}px`)
    .join(", ");
  for (const file of webFiles()) {
    if (ICON_FILES.has(file)) continue;
    const source = readFileSync(join(root, file), "utf8");
    const kind = file.endsWith(".css") ? "css" : "script";
    for (const { line, text } of offClassBreakpoints(source, kind, widths)) {
      failures.push(
        `${file}:${line}: \`${text}\` breaks at no size class; a width query breaks at one of ` +
          `${named}, in px (docs/standards/ui.md).`,
      );
    }
  }
}

const FONT_WEIGHT_FIX =
  "sets a font weight on a screen; take a type role: font: var(--typography-<role>) with its " +
  "letter-spacing, adding a role to design/tokens/ if none fits (docs/standards/ui.md).";
/** The one value of `font` that sets no weight of its own: a role, which carries its own. */
const ROLE_FONT = /^var\(\s*--typography-[a-z0-9-]+\s*\)$/;

/**
 * A script's property for the weight, as a key, a shorthand or an attribute (`fontWeight:`,
 * `{ fontWeight }`, `fontWeight="bold"`, a line of its own) or quoted as CSS spells it; a word in a
 * string or a read isn't one.
 */
const SCRIPT_WEIGHT = /\b(fontWeight)\b(?=\s*(?:[:,}=]|$))|["'`](font-weight)["'`](?=\s*:)/;

/** A stylesheet's weights, each by its line, `first` being the line its text starts on. */
function cssWeights(file: string, css: string, first: number): string[] {
  return cssDeclarations(css)
    .filter((d) => {
      const property = d.property.toLowerCase();
      const value = d.value.replace(/\s*!important\s*$/i, "").toLowerCase();
      return (
        property === "font-weight" ||
        (property === "font" && value !== "inherit" && !ROLE_FONT.test(value))
      );
    })
    .map((d) => `${file}:${first + d.line - 1}: \`${d.property}: ${d.value}\` ${FONT_WEIGHT_FIX}`);
}

/**
 * Where a screen of apps/web sets a font weight, each by its line: a stylesheet's `font-weight`
 * of any value, or its `font` shorthand, which resets the weight, unless it is `inherit` or a
 * role (`!important` and case aside); the same in a page's `<style>` blocks; a script's
 * `fontWeight` or `"font-weight"` on a line that isn't a comment's. A screen takes a role, which
 * holds its weight (docs/standards/ui.md). Files that are none of these have none.
 */
export function fontWeightFailures(file: string, text: string): string[] {
  if (file.endsWith(".css")) return cssWeights(file, text, 1);
  if (file.endsWith(".html")) {
    return [...text.matchAll(/<style\b[^>]*>([\s\S]*?)<\/style>/gi)].flatMap((block) => {
      const before = text.slice(0, block.index + block[0].indexOf(">") + 1);
      return cssWeights(file, block[1] ?? "", before.split("\n").length);
    });
  }
  if (!/\.tsx?$/.test(file)) return [];
  return text.split("\n").flatMap((source, i) => {
    const found = COMMENT_LINE.test(source) ? null : SCRIPT_WEIGHT.exec(source);
    const name = found?.[1] ?? found?.[2];
    return name === undefined ? [] : [`${file}:${i + 1}: \`${name}\` ${FONT_WEIGHT_FIX}`];
  });
}

function checkFontWeights(): void {
  for (const file of webFiles().filter((f) => f.startsWith("apps/web/"))) {
    failures.push(...fontWeightFailures(file, readFileSync(join(root, file), "utf8")));
  }
}

const EDGES_FILE = "packages/web-ui/src/ui.css";
const INSET = /\bsafe-area-inset-[a-z-]+/;

/**
 * Where a file of the web reads the screen's safe area itself, each by its line, comments aside.
 * Only `ui.css` does, once for each `--edge-*` length: a box inside one that keeps clear of an
 * edge has 0 for it, which `env()` can't tell it, so a second reading pads twice.
 */
export function safeAreaFailures(file: string, text: string): string[] {
  const read = file.endsWith(".css")
    ? cssDeclarations(text)
        .filter((d) => file !== EDGES_FILE || !d.property.startsWith("--edge-"))
        .map((d) => ({ line: d.line, name: INSET.exec(d.value)?.[0] }))
    : text.split("\n").map((source, i) => ({
        line: i + 1,
        name: COMMENT_LINE.test(source) ? undefined : INSET.exec(source)?.[0],
      }));
  return read.flatMap(({ line, name }) =>
    name === undefined
      ? []
      : [
          `${file}:${line}: \`${name}\` is read outside ${EDGES_FILE}'s --edge-* lengths; pad by ` +
            "var(--edge-<side>), which is 0 where a box around it already does " +
            "(docs/standards/ui.md § The app shell).",
        ],
  );
}

function checkSafeArea(): void {
  for (const file of webFiles()) {
    failures.push(...safeAreaFailures(file, readFileSync(join(root, file), "utf8")));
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

/**
 * The TypeScript and JavaScript sources by extension, each with the outputs it compiles to beside
 * itself: a `.ts`, `.tsx`, `.js` or `.jsx` to `.js` and `.d.ts`, a `.mts` or `.mjs` to `.mjs` and
 * `.d.mts`, a `.cts` or `.cjs` to `.cjs` and `.d.cts`. Sources of one family share their outputs.
 */
const COMPILED_SOURCE = /\.(?<ext>[cm]?[jt]sx?)$/;
type OutputFamily = "" | "m" | "c";
const OUTPUTS_BY_FAMILY: Readonly<Record<OutputFamily, { js: string; declaration: string }>> = {
  "": { js: ".js", declaration: ".d.ts" },
  m: { js: ".mjs", declaration: ".d.mts" },
  c: { js: ".cjs", declaration: ".d.cts" },
};

const DECLARATION = /\.d\.(?<family>[cm]?)ts$/;

const isOutputFamily = (value: string | undefined): value is OutputFamily =>
  value === "" || value === "m" || value === "c";

const stemOf = (file: string) =>
  DECLARATION.test(file) ? file.replace(DECLARATION, "") : file.replace(COMPILED_SOURCE, "");

const outputFamily = (file: string): OutputFamily | undefined => {
  const ext = COMPILED_SOURCE.exec(file)?.groups?.["ext"];
  if (ext === undefined) return undefined;
  return ext.startsWith("m") ? "m" : ext.startsWith("c") ? "c" : "";
};

const folderOf = (file: string) => file.slice(0, file.lastIndexOf("/") + 1);

/** Which parts of two paths that agree once lower-cased are spelled differently. */
function partsInOtherCase(first: string, second: string): string | undefined {
  const folder = folderOf(first) !== folderOf(second);
  const name =
    stemOf(first.slice(folderOf(first).length)) !== stemOf(second.slice(folderOf(second).length));
  if (folder && name) return "folder and name";
  return folder ? "folder" : name ? "name" : undefined;
}

/**
 * Each pair of `files` that a case-insensitive filesystem, such as the macOS and Windows defaults,
 * can't hold apart: paths equal once lower-cased, or sources of one output family whose stems are,
 * since they compile to the same files beside each other (see `OUTPUTS_BY_FAMILY`). The second also
 * catches `a.ts` beside `a.tsx`, which share their outputs on every filesystem, while `a.ts` beside
 * `a.mts` doesn't clash: they emit `a.js` and `a.mjs`. A declaration, `a.d.ts` and likewise
 * `.d.mts` and `.d.cts`, clashes with a source of its family that emits its name in another case;
 * in the same case it passes, being no clash for a filesystem and either `tsc`'s to refuse or the
 * normal `a.d.ts` beside `a.js`. A file beside a folder, or a folder beside another, that agree
 * once lower-cased clash too (see `folderClashFailures`).
 */
export function caseClashFailures(files: readonly string[]): string[] {
  return [...fileClashFailures(files), ...folderClashFailures(files)];
}

const CANT_TELL_APART =
  "which a case-insensitive filesystem, such as the macOS and Windows defaults, can't tell apart; " +
  "rename one.";

/**
 * Each folder a path in `files` sits in, spelled as it is, by its lower-cased path: git holds no
 * folders, so they are the paths' prefixes.
 */
function foldersByLowerCase(files: readonly string[]): Map<string, string[]> {
  const folders = new Map<string, string[]>();
  for (const file of files.toSorted()) {
    for (let end = file.indexOf("/"); end !== -1; end = file.indexOf("/", end + 1)) {
      const folder = file.slice(0, end);
      const spellings = folders.get(folder.toLowerCase());
      if (spellings === undefined) folders.set(folder.toLowerCase(), [folder]);
      else if (!spellings.includes(folder)) spellings.push(folder);
    }
  }
  return folders;
}

/**
 * Each file beside a folder, and each folder beside another, that a case-insensitive filesystem
 * can't hold apart. The second merge into one folder there, which git then sees under two
 * spellings. A folder inside a clashing one is left out: its own spellings differ only in the
 * clash above it.
 */
function folderClashFailures(files: readonly string[]): string[] {
  const filesByLowerCase = new Map<string, string[]>();
  for (const file of files.toSorted()) {
    const same = filesByLowerCase.get(file.toLowerCase());
    if (same === undefined) filesByLowerCase.set(file.toLowerCase(), [file]);
    else same.push(file);
  }
  const out: string[] = [];
  for (const [lower, spellings] of foldersByLowerCase(files)) {
    for (const file of filesByLowerCase.get(lower) ?? []) {
      for (const folder of spellings) {
        if (folder === file) continue;
        out.push(
          `${file} is a file and ${folder}/ is a folder; they differ only in case, ${CANT_TELL_APART}`,
        );
      }
    }
    const byParent = Map.groupBy(spellings, folderOf);
    for (const [first, ...others] of byParent.values()) {
      for (const other of others) {
        out.push(
          `${first}/ and ${other}/ are folders that differ only in case, ${CANT_TELL_APART}`,
        );
      }
    }
  }
  return out;
}

function fileClashFailures(files: readonly string[]): string[] {
  const paths = new Map<string, string>();
  const sourcesByStem = new Map<string, string[]>();
  const declarations: { file: string; family: OutputFamily }[] = [];
  const out: string[] = [];
  for (const file of files.toSorted()) {
    const lower = file.toLowerCase();
    const samePath = paths.get(lower);
    if (samePath !== undefined) {
      out.push(
        `${samePath} and ${file} differ only in case, which a case-insensitive filesystem, such ` +
          "as the macOS and Windows defaults, can't tell apart; rename one.",
      );
      continue;
    }
    paths.set(lower, file);
    const declared = DECLARATION.exec(file)?.groups?.["family"];
    if (isOutputFamily(declared)) {
      declarations.push({ file, family: declared });
      continue;
    }
    const family = outputFamily(file);
    if (family === undefined) continue;
    const key = `${family}:${lower.replace(COMPILED_SOURCE, "")}`;
    const sameStemSources = sourcesByStem.get(key) ?? [];
    sourcesByStem.set(key, [...sameStemSources, file]);
    const [sameStem] = sameStemSources;
    if (sameStem === undefined) continue;
    const { js, declaration } = OUTPUTS_BY_FAMILY[family];
    const stem = stemOf(sameStem);
    const outputs = `${stem}${js} and ${stem}${declaration}`;
    const differing = partsInOtherCase(sameStem, file);
    out.push(
      `${sameStem} and ${file} compile to the same outputs, ${outputs}` +
        (differing === undefined
          ? "; rename one."
          : `, and differ in case in their ${differing}, which a case-insensitive filesystem, such as ` +
            "the macOS and Windows defaults, can't tell apart; rename one."),
    );
  }
  for (const { file, family } of declarations) {
    const sources = sourcesByStem.get(`${family}:${stemOf(file).toLowerCase()}`) ?? [];
    const source = sources.find((candidate) => partsInOtherCase(candidate, file) !== undefined);
    if (source === undefined) continue;
    out.push(
      `${source} emits ${stemOf(source)}${OUTPUTS_BY_FAMILY[family].declaration}, and ${file} ` +
        `differs from it in case in its ${partsInOtherCase(source, file)}, ${CANT_TELL_APART}`,
    );
  }
  return out;
}

function checkCaseClashes(): void {
  failures.push(...caseClashFailures(repoFiles()));
}

function checkSignalChokepoints(): void {
  failures.push(...signalChokepointFailures(repoFiles(), readRepoFile));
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

// Every widget in packages/web-ui has a story in the gallery (docs/standards/ui.md), which is what
// its screenshots and axe run read.
const UI_DIR = "packages/web-ui/src/";
/** How a module outside it names one of its files: the package's exports map `./*` to `./src/*`. */
const UI_PACKAGE = "@bazhen/web-ui/";
const IDENTIFIER = "[A-Za-z_$][\\w$]*";
const VALUE_EXPORT = new RegExp(
  `^export\\s+(?:default\\s+)?(?:declare\\s+)?(?:async\\s+)?(?:abstract\\s+)?` +
    `(?:function\\s*\\*?|const\\s+enum|const|let|var|class|enum)\\s+(${IDENTIFIER})`,
);
const TYPE_EXPORT = /^export\s+(?:declare\s+)?(?:type|interface)\b/;
const NAMED_IMPORT = /import\s+(?:type\s+)?\{([^}]*)\}\s*from\s*["']([^"']+)["']/g;
const DEFAULT_IMPORT = new RegExp(`import\\s+(${IDENTIFIER})\\s*from\\s*["']([^"']+)["']`, "g");
const STORY_META = new RegExp(`export\\s+default\\s*\\{[^}]*?\\bcomponent\\s*:\\s*(${IDENTIFIER})`);

/** What a generator writes into the design system: data that a component with a story draws. */
const GENERATED_UI = new Set(["packages/web-ui/src/icons.generated.tsx"]);

/** What stories are written with: no widget, so it has no story of its own. */
const STORY_KIT = "packages/web-ui/src/story-kit.tsx";

/** A source file of the design system whose components need stories. */
const isWidgetFile = (file: string) =>
  file.startsWith(UI_DIR) &&
  /\.tsx?$/.test(file) &&
  !/\.(stories|test|medium\.test)\.tsx?$/.test(file) &&
  !file.endsWith(".d.ts") &&
  !GENERATED_UI.has(file) &&
  file !== STORY_KIT;

const STATIC_IMPORT = /\bimport\s*(type\b\s*)?([^;]*?)\s*from\s*["']([^"']+)["']/g;
const RE_EXPORT = /\bexport\s*(?:type\b\s*)?(?:\*|\{)[^;]*?from\s*["']([^"']+)["']/g;
const DYNAMIC_IMPORT = /(?<!\btypeof\s*)\bimport\s*\(/g;

/**
 * Whether a `.ts` file of the design system may take values from `spec`: none of them makes an
 * element. A bundled face's import is its URL.
 */
const takesValuesFrom = (spec: string) =>
  spec === "react" ||
  spec === "./tokens.generated.json" ||
  spec === "./tokens.generated.terminal.json" ||
  (/^\.\.?\//.test(spec) && spec.endsWith(".ts")) ||
  /^\.\/font\/[\w-]+\.woff2$/.test(spec);

/**
 * The values a `.ts` file of the design system may take from a module it otherwise may not, by
 * name: each holds state and makes no element. React Aria's toast queue is the one, since the app
 * keeps a single queue outside any component.
 */
const STATE_VALUES: Readonly<Record<string, readonly string[]>> = {
  "react-stately": ["ToastQueue"],
};

/**
 * What a `.ts` file of the design system takes that could make an element. Components live in
 * `.tsx` files, which the story check reads, so a `.ts` file there takes types from anywhere but
 * values only from react's hooks, other `.ts` modules, the generated tokens, the bundled faces'
 * URLs and `STATE_VALUES`, and re-exports and loads nothing.
 */
function elementImports(source: string): string[] {
  const code = stripComments(source);
  const found = [
    ...[...code.matchAll(RE_EXPORT)].map(([, spec]) => `a re-export from ${spec}`),
    ...[...code.matchAll(DYNAMIC_IMPORT)].map(() => "an import()"),
  ];
  for (const [, typeOnly, clause = "", spec = ""] of code.matchAll(STATIC_IMPORT)) {
    if (typeOnly !== undefined) continue;
    if (!takesValuesFrom(spec)) {
      const items = /\{([^}]*)\}/.exec(clause)?.[1] ?? "";
      const named = items
        .split(",")
        .map((n) => n.trim())
        .filter((n) => n !== "");
      const outside = clause
        .replace(/\{[^}]*\}/, "")
        .replace(/,/g, " ")
        .trim();
      const values = named.filter((n) => !n.startsWith("type "));
      const allowed = STATE_VALUES[spec];
      if (outside !== "" || (allowed === undefined && values.length > 0)) {
        found.push(`an import from ${spec}`);
      } else if (allowed !== undefined) {
        for (const item of values) {
          const name = item.split(/\s+as\s+/)[0] ?? "";
          if (!allowed.includes(name)) found.push(`${name} from ${spec}`);
        }
      }
      continue;
    }
    if (spec !== "react") continue;
    const named = /\{([^}]*)\}/.exec(clause)?.[1] ?? "";
    const outside = clause
      .replace(/\{[^}]*\}/, "")
      .replace(/,/g, " ")
      .trim();
    if (outside.startsWith("*")) found.push("a namespace import of react");
    else if (outside !== "") found.push("a default import of react");
    for (const item of named.split(",").map((n) => n.trim())) {
      const name = item.split(/\s+as\s+/)[0] ?? "";
      if (name !== "" && !name.startsWith("type ") && !/^use[A-Z]/.test(name)) {
        found.push(`${name} from react`);
      }
    }
  }
  return found;
}

/** Where a story file's default export says its `component` comes from, as `<file>#<name>`. */
function storyComponent(file: string, source: string): string | undefined {
  const code = stripComments(source);
  const local = STORY_META.exec(code)?.[1];
  if (local === undefined) return undefined;
  const from = (spec: string) =>
    spec.startsWith(UI_PACKAGE)
      ? `${UI_DIR}${spec.slice(UI_PACKAGE.length)}`
      : posix.normalize(posix.join(posix.dirname(file), spec));
  for (const [, names = "", spec = ""] of code.matchAll(NAMED_IMPORT)) {
    for (const name of names.split(",")) {
      const [imported = "", as = imported] = name
        .trim()
        .replace(/^type\s+/, "")
        .split(/\s+as\s+/);
      if (as === local) return `${from(spec)}#${imported}`;
    }
  }
  for (const [, name, spec = ""] of code.matchAll(DEFAULT_IMPORT)) {
    if (name === local) return `${from(spec)}#default`;
  }
  return undefined;
}

/**
 * Each value the design system exports that no story covers, and each export the check can't name.
 * A story covers an export when its default export's `component` is imported from the export's file
 * under the export's name. `ui` and `stories` are sources keyed by repository-relative path.
 */
export function storyGaps(
  ui: Readonly<Record<string, string>>,
  stories: Readonly<Record<string, string>>,
): string[] {
  const covered = new Set(
    Object.entries(stories).flatMap(([file, source]) => storyComponent(file, source) ?? []),
  );
  const gaps = Object.entries(stories)
    .filter(([, source]) => /^export\s+default\s+(?!\{)/m.test(stripComments(source)))
    .map(
      ([file]) =>
        `${file}: its default export isn't an object literal, so the story check can't read ` +
        "its component. Write `export default { title, component } satisfies StoryMeta`.",
    );
  for (const [file, source] of Object.entries(ui)) {
    if (!isWidgetFile(file)) continue;
    if (file.endsWith(".ts")) {
      gaps.push(
        ...elementImports(source).map(
          (what) =>
            `${file}: takes ${what}, but a .ts file holds no component, so it takes values only ` +
            "from react's hooks, other .ts modules, the generated tokens, the bundled faces in " +
            "font/ and react-stately's ToastQueue. Write the component " +
            "in a .tsx file with a story (docs/standards/ui.md, The gallery).",
        ),
      );
      continue;
    }
    for (const line of stripComments(source).split("\n")) {
      if (!line.startsWith("export") || TYPE_EXPORT.test(line)) continue;
      const name = VALUE_EXPORT.exec(line)?.[1];
      if (name === undefined) {
        gaps.push(
          `${file}: \`${line.trim()}\` exports what the story check can't name. Export each ` +
            "component by its declaration (`export function Name`).",
        );
        continue;
      }
      const isDefault = /^export\s+default\b/.test(line);
      if (covered.has(`${file}#${name}`) || (isDefault && covered.has(`${file}#default`))) {
        continue;
      }
      const stem = file.slice(UI_DIR.length).replace(/\.tsx?$/, "");
      gaps.push(
        `${file}: ${name} has no story. Add ${stem}.stories.tsx beside it whose default export ` +
          `is { title, component: ${name} } (docs/standards/ui.md, The gallery).`,
      );
    }
  }
  return gaps;
}

const sourcesOf = (files: string[]) =>
  Object.fromEntries(files.map((f) => [f, readFileSync(join(root, f), "utf8")]));

function checkStories(): void {
  const web = STORY_DIRS.flatMap((dir) => filesUnder(dir.slice(0, -1)));
  failures.push(
    ...storyGaps(
      sourcesOf(web.filter(isWidgetFile)),
      sourcesOf(web.filter((f) => f.endsWith(".stories.tsx"))),
    ),
  );
}

/**
 * The files of an area with layers that the layers don't hold: each file of its `src/` sits in one
 * of the layers' folders, or is its entry, a module that imports the entry, or a test of either.
 * A folder no layer names has no import rule, so through it any folder could reach any other. Its
 * scripts are `.ts` or `.tsx`, which the rules' globs match, beside the `.css` a layer styles itself
 * with; a layer that holds no JSX holds only `.ts`, since JSX brings in React's runtime. `files`
 * are repository-relative.
 */
export function layerStrays(files: readonly string[], areas: readonly Area[]): string[] {
  const strays: string[] = [];
  for (const area of areas) {
    if (area.layers === undefined) continue;
    const src = `${area.dir}/src/`;
    const roots = area.entry
      ? [area.entry.module, ...area.entry.importedBy].map((f) => f.replace(/^src\//, ""))
      : [];
    const isRoot = (name: string) =>
      roots.some((r) => {
        const stem = r.replace(/\.tsx?$/, "");
        return name === r || new RegExp(`^${stem}\\.(?:[a-z]+\\.)?test\\.ts$`).test(name);
      });
    const folders = new Map(area.layers.map((l) => [l.folder, l]));
    const fix =
      "Move it into a layer, or name the folder among the layers in scripts/lint-config.ts's " +
      "MATRIX with what it may import (docs/app-architecture.md §2, §9).";
    for (const file of files) {
      if (!file.startsWith(src)) continue;
      const rest = file.slice(src.length);
      const slash = rest.indexOf("/");
      if (slash === -1) {
        if (!isRoot(rest)) {
          strays.push(
            `${file}: ${src} holds only its layers' folders and ${roots.join(", ")}. ${fix}`,
          );
        }
        continue;
      }
      const folder = rest.slice(0, slash);
      const layer = folders.get(folder);
      if (layer === undefined) {
        strays.push(`${file}: ${src}${folder}/ is none of ${area.dir}'s layers. ${fix}`);
      } else if (layer.tsOnly === true && !file.endsWith(".ts")) {
        strays.push(
          `${file}: ${src}${folder}/ holds only .ts: JSX would bring in React's runtime, which it ` +
            "may not import, and the import rules read only .ts and .tsx (docs/app-architecture.md " +
            "§2, §9). Draw it in a layer above.",
        );
      } else if (!/\.(?:tsx?|css)$/.test(file)) {
        strays.push(
          `${file}: ${src} holds only .ts and .tsx, the scripts its import rules read, and .css ` +
            "(docs/app-architecture.md §9). Rename it, or keep an asset in packages/web-ui.",
        );
      }
    }
  }
  return strays;
}

function checkLayers(): void {
  failures.push(...layerStrays(repoFiles(), MATRIX));
}

function checkSuppressions(): void {
  for (const file of repoFiles().filter((f) => SUPPRESSION_FILES.test(f))) {
    failures.push(...suppressionFailures(file, readFileSync(join(root, file), "utf8")));
  }
}

function checkSelections(): void {
  const sheets = STORY_DIRS.flatMap((dir) => filesUnder(dir.slice(0, -1))).filter((f) =>
    f.endsWith(".css"),
  );
  failures.push(...selectionFailures(sourcesOf(sheets)), ...ringFailures(sourcesOf(sheets)));
}

function checkHolderMajor(): void {
  failures.push(...holderMajorFailures(root));
}

/** Every check `make check` runs, in order. */
export const STANDARDS_CHECKS: readonly (() => void)[] = [
  checkSiblingTests,
  checkWebTokens,
  checkPrimitives,
  checkBreakpoints,
  checkFontWeights,
  checkSafeArea,
  checkSelections,
  checkStories,
  checkLayers,
  checkSignalChokepoints,
  checkSuppressions,
  checkCaseClashes,
  checkHolderMajor,
];

if (isMain(import.meta)) {
  for (const check of STANDARDS_CHECKS) check();

  if (failures.length > 0) {
    console.error(`Standards check failed:\n${failures.map((f) => `  - ${f}`).join("\n")}`);
    process.exit(1);
  }
}
