// `make tokens`: writes each colour's hex fallback into design/tokens/ from its components, then
// writes the web's stylesheet and resolved colours, and the holder's, the protocol's and the
// daemon's, from the source, with the bundled fonts of design/fonts/ and their licences. With `--check`, as
// `make check` runs it, writes nothing and fails when the source is invalid, a hex disagrees with
// its components, a font file isn't the one its pin records, or a generated file isn't what the
// source makes.

import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, posix, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { isMain } from "./is-main.ts";
import { drift } from "./protocol-schema.ts";
import {
  assetUrl,
  covers,
  fillHex,
  filesOf,
  type FontPin,
  fontProblems,
  load,
  parseJson,
  PIN_FILE,
  problemsOf,
  readFontPin,
  readResolver,
  serialize,
  type Source,
} from "./token-source.ts";
import {
  daemonPalettes,
  holderColours,
  PALETTES_OUT,
  PROTOCOL_OUT,
  protocolColours,
  RUST_OUT,
} from "./tokens-rust.ts";
import {
  colours,
  css,
  modeColourProblems,
  primitives,
  terminalProblems,
  terminalSchemeProblems,
  themeColourProblems,
  themesOf,
  type WebFont,
  webProblems,
} from "./tokens-web.ts";
import { WEB_PUBLIC } from "./web-public.ts";
import { readWoff2, sha256 } from "./woff2.ts";

export const RESOLVER = "design/tokens/bazhen.resolver.json";
export const CSS_OUT = "packages/web-ui/src/tokens.generated.css";
export const JSON_OUT = "packages/web-ui/src/tokens.generated.json";
/** Apart from `JSON_OUT`, which only tests and the gallery read: the app loads it. */
export const TERMINAL_OUT = "packages/web-ui/src/tokens.generated.terminal.json";
/** Apart from both: only the gallery's stories read it. */
export const PRIMITIVES_OUT = "packages/web-ui/src/tokens.generated.primitives.json";

export const FONTS_DIR = "design/fonts";
/** Where the page ships a bundled family's licence. */
export const licenceOut = (family: string) => `${WEB_PUBLIC}/fonts/${family}-OFL.txt`;

const DIR = RESOLVER.slice(0, RESOLVER.lastIndexOf("/") + 1);

/** A folder of design/fonts/: its repository path and every file in it, by name. */
export interface FontFolder {
  readonly dir: string;
  readonly files: ReadonlyMap<string, Uint8Array>;
}

/** Every folder of design/fonts/, as `root` holds it. */
export const fontFolders = (root: string): FontFolder[] =>
  readdirSync(join(root, FONTS_DIR), { withFileTypes: true })
    .filter((d) => d.isDirectory())
    .map((d) => {
      const dir = `${FONTS_DIR}/${d.name}`;
      const names = readdirSync(join(root, dir)).toSorted();
      return { dir, files: new Map(names.map((n) => [n, readFileSync(join(root, dir, n))])) };
    });

/** A folder's pin, or throws when it has none or it doesn't parse. */
export function pinOf(folder: FontFolder): FontPin {
  const where = `${folder.dir}/${PIN_FILE}`;
  const bytes = folder.files.get(PIN_FILE);
  if (bytes === undefined) throw new Error(`${where}: missing`);
  return readFontPin(parseJson(new TextDecoder().decode(bytes)), where);
}

/** The licence notice the page ships for a bundled family. */
const licence = (pin: FontPin, ofl: Uint8Array) =>
  [
    `${pin.family}, from ${pin.repository} ${pin.release}`,
    assetUrl(pin),
    `sha256 ${pin.sha256}`,
    "",
    `The app's text face is this release's ${pin.family} webfonts, unchanged, under the SIL Open`,
    "Font License 1.1:",
    "",
    new TextDecoder().decode(ofl).trim(),
    "",
  ].join("\n");

/** Each folder as the stylesheet loads it, and its licence notice, or every problem with them. */
function bundled(fonts: readonly FontFolder[]): {
  web: WebFont[];
  notices: Record<string, string>;
  problems: string[];
} {
  const web: WebFont[] = [];
  const notices: Record<string, string> = {};
  const problems: string[] = [];
  const stylesheetDir = posix.dirname(CSS_OUT);
  for (const folder of fonts) {
    let pin: FontPin;
    try {
      pin = pinOf(folder);
    } catch (e) {
      problems.push(...problemsOf(e));
      continue;
    }
    const wrong = fontProblems(folder.dir, pin, folder.files, sha256);
    const regular = pin.faces.find((f) => covers(f.weight, 400));
    if (regular === undefined)
      wrong.push(`${folder.dir}: no face drawing 400 to fit the fallback to`);
    const regularBytes = regular && folder.files.get(regular.file);
    const ofl = folder.files.get(pin.licence.file);
    if (wrong.length > 0 || regularBytes === undefined || ofl === undefined) {
      problems.push(...wrong);
      continue;
    }
    web.push({
      family: pin.family,
      faces: pin.faces.map((f) => ({
        url: posix.relative(stylesheetDir, `${folder.dir}/${f.file}`),
        weight: f.weight,
      })),
      regular: readWoff2(regularBytes),
    });
    notices[licenceOut(pin.family)] = licence(pin, ofl);
  }
  return { web, notices, problems };
}

/**
 * The source's files, by their path relative to the resolver, as `read` gives them: those the
 * resolver names, and every token file `list` finds beside them, so `load` refuses one the
 * resolver doesn't name rather than never seeing it.
 */
export function sourceOf(read: (path: string) => string, list: () => readonly string[]): Source {
  const resolver = parseJson(read(RESOLVER));
  const named = filesOf(readResolver(resolver));
  const found = list().filter((f) => f.endsWith(".tokens.json"));
  const files = new Map(
    [...new Set([...named, ...found])].map((f) => [f, parseJson(read(DIR + f))]),
  );
  return { resolver, files };
}

/** Every file under design/tokens/, by its path relative to the resolver. */
export const tokenFiles = (root: string): string[] =>
  readdirSync(join(root, DIR), { recursive: true, encoding: "utf8" }).map((f) =>
    f.split(sep).join("/"),
  );

/** Every generated file, by its repository path, as the source and the bundled fonts make it. */
export function outputs(source: Source, fonts: readonly FontFolder[]): Record<string, string> {
  const { resolver, permutations } = load(source);
  const { web, notices, problems: fontIssues } = bundled(fonts);
  const problems = [
    ...webProblems(resolver),
    ...terminalProblems(permutations),
    ...terminalSchemeProblems(permutations),
    ...modeColourProblems(permutations),
    ...themeColourProblems(permutations),
    ...fontIssues,
  ];
  if (problems.length > 0) throw new Error(problems.join("\n"));
  const resolved = colours(permutations);
  return {
    [CSS_OUT]: css(resolver, permutations, web),
    [JSON_OUT]: `${JSON.stringify({ theme: resolved.theme }, null, 2)}\n`,
    [TERMINAL_OUT]: `${JSON.stringify({ names: Object.fromEntries(resolver.themes), terminal: resolved.terminal }, null, 2)}\n`,
    [PRIMITIVES_OUT]: `${JSON.stringify(primitives(permutations), null, 2)}\n`,
    [RUST_OUT]: holderColours(resolved.terminal),
    [PROTOCOL_OUT]: protocolColours(themesOf(resolver)),
    [PALETTES_OUT]: daemonPalettes(themesOf(resolver), resolved.terminal),
    ...notices,
  };
}

/** Each source file whose hex fallbacks `make tokens` would rewrite, with its new text. */
export function hexFills(source: Source, read: (path: string) => string): Record<string, string> {
  return Object.fromEntries(
    [...source.files].flatMap(([file, doc]) => {
      const text = serialize(fillHex(doc));
      return text === serialize(doc) || text === read(DIR + file) ? [] : [[DIR + file, text]];
    }),
  );
}

if (isMain(import.meta)) {
  const root = fileURLToPath(new URL("../", import.meta.url));
  const read = (path: string) => readFileSync(join(root, path), "utf8");
  const onDisk = (path: string) => (existsSync(join(root, path)) ? read(path) : undefined);
  const list = () => tokenFiles(root);
  const check = process.argv.includes("--check");
  try {
    const source = sourceOf(read, list);
    if (!check) {
      for (const [path, text] of Object.entries(hexFills(source, read))) {
        writeFileSync(join(root, path), text);
      }
    }
    const expected = outputs(check ? source : sourceOf(read, list), fontFolders(root));
    const actual = Object.fromEntries(
      Object.keys(expected).flatMap((p) => {
        const text = onDisk(p);
        return text === undefined ? [] : [[p, text]];
      }),
    );
    const stale = drift(expected, actual);
    if (check && stale.length > 0) {
      console.error(`${stale.join(", ")}: not what design/tokens/ makes; run \`make tokens\`.`);
      process.exit(1);
    }
    for (const path of stale) writeFileSync(join(root, path), expected[path] ?? "");
  } catch (e) {
    console.error(`design/tokens/, design/fonts/:\n${problemsOf(e).join("\n")}`);
    process.exit(1);
  }
}
