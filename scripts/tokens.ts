// `make tokens`: writes each colour's hex fallback into design/tokens/ from its components, then
// writes the web's stylesheet and resolved colours, and the holder's terminal colours, from the
// source. With `--check`, as
// `make check` runs it, writes nothing and fails when the source is invalid, a hex disagrees with
// its components, or a generated file isn't what the source makes.

import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { isMain } from "./is-main.ts";
import { drift } from "./protocol-schema.ts";
import {
  fillHex,
  filesOf,
  load,
  parseJson,
  problemsOf,
  readResolver,
  serialize,
  type Source,
} from "./token-source.ts";
import { holderColours, RUST_OUT } from "./tokens-rust.ts";
import {
  colours,
  css,
  modeColourProblems,
  terminalProblems,
  terminalSchemeProblems,
  webProblems,
} from "./tokens-web.ts";

export const RESOLVER = "design/tokens/bazhen.resolver.json";
export const CSS_OUT = "apps/web/src/ui/tokens.generated.css";
export const JSON_OUT = "apps/web/src/ui/tokens.generated.json";

const DIR = RESOLVER.slice(0, RESOLVER.lastIndexOf("/") + 1);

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

/** Every generated file, by its repository path, as the source makes it. */
export function outputs(source: Source): Record<string, string> {
  const { resolver, permutations } = load(source);
  const problems = [
    ...webProblems(resolver),
    ...terminalProblems(permutations),
    ...terminalSchemeProblems(permutations),
    ...modeColourProblems(permutations),
  ];
  if (problems.length > 0) throw new Error(problems.join("\n"));
  const resolved = colours(permutations);
  return {
    [CSS_OUT]: css(resolver, permutations),
    [JSON_OUT]: `${JSON.stringify(resolved, null, 2)}\n`,
    [RUST_OUT]: holderColours(resolved.terminal),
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
    const expected = outputs(check ? source : sourceOf(read, list));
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
    console.error(`design/tokens/:\n${problemsOf(e).join("\n")}`);
    process.exit(1);
  }
}
