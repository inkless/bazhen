// The bases of the standards corpus's families whose input the check's own constants build: the
// standard Makefile, from MAKEFILE_SETTINGS, GATE_STEPS and RUST_GATE_TARGETS. A family's file holds its base as a frozen snapshot, and its cases
// hold edits over it, so a change to a constant fails the corpus rather than passing it unseen.
// `make corpus-bases` writes each base again from the live constants; the edits then re-apply,
// and one that no longer does fails, naming its case.
//
// Run directly, this rewrites the bases in standards/corpus/.

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { fileURLToPath } from "node:url";
import { parse } from "smol-toml";
import {
  GATE_STEPS,
  HELP_COMMAND,
  MAKEFILE_SETTINGS,
  OWN_ARGS,
  RUST_GATE_TARGETS,
} from "./check-standards.ts";

/** The command that writes the bases again, which a stale base's failure names. */
export const REBUILD_COMMAND = "make corpus-bases";

/** A .PHONY target of a Makefile, its recipe a line each, with `doc` after its `##`. */
export const makeRule = (name: string, lines: readonly string[], doc?: string) =>
  `.PHONY: ${name}\n${name}:${doc === undefined ? "" : ` ## ${doc}`}\n` +
  lines.map((line) => `\t${line}\n`).join("");

/** A package.json with these scripts. */
export const packageJson = (scripts: Record<string, string>) => JSON.stringify({ scripts });

/** The Makefile the standard asks for: its settings, and each gate target it names. */
export const standardMakefile = [
  ...MAKEFILE_SETTINGS,
  "",
  makeRule("help", [HELP_COMMAND], "This menu"),
  makeRule(
    "check",
    (GATE_STEPS["check"] ?? []).map((step) => `$(MAKE) ${step}`),
    "Every gate",
  ),
  makeRule("check-ts", ["$(MAKE) format-check"], "Half"),
  makeRule(
    "check-rust",
    ["$(MAKE) rust-schema-check", "$(MAKE) lint-rust", "$(MAKE) deny"],
    "Half",
  ),
  makeRule("format-check", ["$(MAKE) gate-fmt", `exec oxfmt --check ${OWN_ARGS}`], "Formatting"),
  makeRule("rust-schema-check", [`exec scripts/xtask.sh xtask schema --check ${OWN_ARGS}`]),
  ...Object.entries(RUST_GATE_TARGETS).map(([name, command]) =>
    makeRule(name, [`exec ${command} ${OWN_ARGS}`]),
  ),
].join("\n");

/** The base of each family the constants build, by family, as the live constants build it. */
export const BUILT_BASES: Readonly<Record<string, Readonly<Record<string, string>>>> = {
  makefile: {
    Makefile: standardMakefile,
    "package.json": packageJson({ prepare: "husky" }),
    "apps/web/package.json": JSON.stringify({ dependencies: { vite: "1.0.0" } }),
  },
};

const ROOT = join(fileURLToPath(import.meta.url), "../..");
const corpusFile = (family: string) => join(ROOT, "standards/corpus", `${family}.toml`);

/**
 * Why `toml`, the file of a built family, holds a base other than `built`: a message naming the
 * command that writes it again, or undefined when they agree.
 */
export function staleBase(family: string, toml: string, built: Readonly<Record<string, string>>) {
  const doc = parse(toml) as { base?: { files?: Record<string, unknown> } };
  const held = doc.base?.files ?? {};
  const differ = [...new Set([...Object.keys(held), ...Object.keys(built)])]
    .filter((path) => held[path] !== built[path])
    .toSorted();
  return differ.length === 0
    ? undefined
    : `standards/corpus/${family}.toml: its base differs from what the check's constants build ` +
        `(${differ.join(", ")}); run \`${REBUILD_COMMAND}\` to write it again.`;
}

/** Whether `text` holds a control character other than a tab or a newline. */
function hasControl(text: string): boolean {
  for (let at = 0; at < text.length; at++) {
    const code = text.charCodeAt(at);
    if ((code < 0x20 && code !== 0x09 && code !== 0x0a) || code === 0x7f) return true;
  }
  return false;
}

/** Why each built family's file holds a stale base, read from standards/corpus/: none when all agree. */
export function staleBases(): string[] {
  return Object.entries(BUILT_BASES)
    .map(([family, built]) => staleBase(family, readFileSync(corpusFile(family), "utf8"), built))
    .filter((message) => message !== undefined);
}

/** A TOML string of `text`: a multi-line literal where it can be one, so it reads as written. */
function tomlString(text: string): string {
  const literal = !text.includes("'''") && !hasControl(text) && !text.endsWith("'");
  if (literal && text.includes("\n")) return `'''\n${text}'''`;
  if (literal && !text.includes("'")) return `'${text}'`;
  return JSON.stringify(text);
}

const tomlKey = (key: string) => (/^[A-Za-z0-9_-]+$/u.test(key) ? key : JSON.stringify(key));

/**
 * `toml` with its `[base.files]` table written as `built`, in its order, so a rebuild's diff shows
 * only what changed; everything else as it was. Throws when the file has no such table, or one that isn't followed by a case.
 */
export function withBase(toml: string, built: Readonly<Record<string, string>>): string {
  const start = toml.indexOf("\n[base.files]\n");
  const end = toml.indexOf("\n[[case]]\n", start);
  if (start === -1 || end === -1) throw new Error("no [base.files] table before the first case");
  const table = Object.entries(built).map(
    ([path, text]) => `${tomlKey(path)} = ${tomlString(text)}`,
  );
  const rewritten = `${toml.slice(0, start)}\n[base.files]\n${table.join("\n")}\n${toml.slice(end)}`;
  const back = (parse(rewritten) as { base?: { files?: Record<string, unknown> } }).base?.files;
  // smol-toml's tables have no prototype, so both sides are compared as plain objects.
  if (!isDeepStrictEqual({ ...back }, { ...built }))
    throw new Error("the rewritten base doesn't read back as built");
  return rewritten;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  for (const [family, built] of Object.entries(BUILT_BASES)) {
    const path = corpusFile(family);
    const toml = readFileSync(path, "utf8");
    if (staleBase(family, toml, built) === undefined) continue;
    writeFileSync(path, withBase(toml, built));
    console.log(`standards/corpus/${family}.toml: base written again`);
  }
}
