// The licences of what is in the web page: of each package with code in it, of the grammars it
// colours code by, and of the icons and colours this repository copied from others. The fonts' are
// files of their own in the page.
import { existsSync, readFileSync } from "node:fs";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "smol-toml";
import { grammars } from "tm-grammars";

const ROOT = fileURLToPath(new URL("../", import.meta.url));

/** The licences a dependency may have: one list for crates and packages, which cargo-deny reads. */
function allowedLicences(): readonly unknown[] {
  const { licenses } = parse(readFileSync(join(ROOT, "deny.toml"), "utf8"));
  const allow: unknown = Reflect.get(Object(licenses), "allow");
  if (!Array.isArray(allow)) throw new Error("deny.toml has no list of licences");
  return allow;
}

/**
 * Whether `licence`, as a package.json names it, is allowed by `list`. It reads a name, and names
 * joined by OR or by AND: anything else isn't allowed until this can read it.
 */
export function isAllowed(licence: unknown, list: readonly unknown[]): boolean {
  if (typeof licence !== "string") return false;
  const allowed = new Set(list.map((name) => String(name).toLowerCase()));
  const has = (name: string) => allowed.has(name.toLowerCase());
  const named = licence.replace(/^\((.*)\)$/, "$1");
  return named.includes(" OR ")
    ? !/[()]| AND /.test(named) && named.split(" OR ").some(has)
    : named.split(" AND ").every(has);
}

/** The licence of the package in `folder`, with every text it brings of it. */
export async function packageLicence(folder: string): Promise<string> {
  const made: unknown = JSON.parse(await readFile(join(folder, "package.json"), "utf8"));
  const [name, version, licence] = ["name", "version", "license"].map((key): unknown =>
    Reflect.get(Object(made), key),
  );
  const called = `${String(name)} ${String(version)}`;
  if (licence === undefined)
    throw new Error(`${called} names no licence, so it can't be in the page`);
  const under = typeof licence === "string" ? licence : JSON.stringify(licence);
  if (!isAllowed(licence, allowedLicences())) {
    throw new Error(
      `${called} is under ${under}, which isn't on deny.toml's list of licences, so it ` +
        "can't be in the page. To allow it, add it there and say in the commit what needs it.",
    );
  }
  const files = (await readdir(folder)).filter((file) =>
    /^(?:licen[cs]e|copying|(?:third_party_)?notices?)\b/i.test(file),
  );
  const texts = await Promise.all(
    files.toSorted().map((file) => readFile(join(folder, file), "utf8")),
  );
  return [`${called} (${under})`, ...texts].join("\n\n").trim();
}

/** What is known of the grammars that Shiki's languages are made from. */
export interface Grammars {
  /** tm-grammars' NOTICE: a part for each licence, with the files that are under it. */
  readonly notice: string;
  /** Where each grammar is from, by its name. */
  readonly sources: ReadonlyMap<string, string>;
  /** Licences that aren't on the list, each let through for one grammar alone. */
  readonly excepted: Readonly<Record<string, string>>;
  /** Grammars the notice leaves out: where each is from, and the file here with its maker's text. */
  readonly kept: Readonly<Record<string, { readonly source: string; readonly file: string }>>;
}

const KEPT = {
  toml: {
    source:
      "https://github.com/textmate/toml.tmbundle/blob/e82b64c1e86396220786846201e9aa3f0a2d9ca2/Syntaxes/TOML.tmLanguage",
    file: "licences/toml.tmbundle/README.mdown",
  },
  yaml: {
    source:
      "https://github.com/textmate/yaml.tmbundle/blob/e54ceae3b719506dba7e481a77cea4a8b576ae46/Syntaxes/YAML.tmLanguage",
    file: "licences/yaml.tmbundle/YAML-license.txt",
  },
};

export const shikiGrammars = (): Grammars => ({
  notice: readFileSync(new URL("NOTICE", import.meta.resolve("tm-grammars")), "utf8"),
  sources: new Map(grammars.map(({ name, source }) => [name, source])),
  // It asks for its text and for where its source is, which its part then says.
  excepted: { terraform: "MPL-2.0" },
  kept: KEPT,
});

/** What colours code in a grammar, without what Shiki or tm-grammars says of it beside that. */
const rules = (grammar: object): string =>
  JSON.stringify(["scopeName", "patterns", "repository"].map((key) => Reflect.get(grammar, key)));

/**
 * Stops unless Shiki's grammars, `modules` by their names, are the ones in our tm-grammars, whose
 * notice is read for them. Shiki's package doesn't say which version it was made from.
 */
export function checkGrammars(modules: ReadonlyMap<string, string>): void {
  const others = [...modules].filter(([name, module]) => {
    // Some are a part of another one, which is there by itself.
    if (!grammars.some((grammar) => grammar.name === name)) return false;
    const text =
      /JSON\.parse\(("(?:[^"\\]|\\.)*")\)/.exec(readFileSync(module, "utf8"))?.[1] ?? '"{}"';
    const file = new URL(`grammars/${name}.json`, import.meta.resolve("tm-grammars"));
    const [shikis, ours]: object[] = [
      JSON.parse(JSON.parse(text)),
      JSON.parse(readFileSync(file, "utf8")),
    ];
    return shikis === undefined || ours === undefined || rules(shikis) !== rules(ours);
  });
  if (others.length > 0) {
    throw new Error(
      `Shiki's ${others.map(([name]) => name).join(", ")} isn't tm-grammars', whose NOTICE has the ` +
        "licences of Shiki's grammars. In package.json, move tm-grammars to the version our Shiki was " +
        "built from: pnpm-lock.yaml in shikijs/shiki names it, at the tag of our Shiki.",
    );
  }
}

/**
 * The licences of the grammars `names`, each text once and in its maker's words. The package Shiki's
 * languages come in brings the licence of Shiki alone. It stops at a grammar whose licence isn't
 * known, or isn't allowed.
 */
export function grammarLicences(
  names: readonly string[],
  { notice, sources, excepted, kept }: Grammars,
  list: readonly unknown[] = allowedLicences(),
): string[] {
  const [, ...parts] = notice.split(/^={50,}\n/m);
  const read = parts.map((part) => ({
    part: part.trim(),
    files: /^Files: +(.+)$/m.exec(part)?.[1]?.split(", ") ?? [],
    licence: /^SPDX: +(.+)$/m.exec(part)?.[1],
  }));
  const licences = names.map((name) => {
    const source = sources.get(name);
    const own = kept[name];
    if (own !== undefined && own.source === source) {
      return `The grammar ${name}, from ${source}\n\n${readFileSync(join(ROOT, own.file), "utf8").trim()}`;
    }
    const one = read.find(({ files }) => files.includes(`${name}.json`));
    if (one === undefined) {
      throw new Error(
        `The grammar ${name}, from ${String(source)}, has no licence that is known, so it can't be ` +
          "in the page. If its maker gives one, put the text in licences/, unchanged, and name it in " +
          "KEPT (scripts/page-licences.ts).",
      );
    }
    if (isAllowed(one.licence, list)) return one.part;
    if (one.licence !== undefined && one.licence === excepted[name]) {
      return `The grammar ${name}, whose source is at ${String(source)}\n\n${one.part}`;
    }
    throw new Error(
      `The grammar ${name} is under ${String(one.licence)}, which isn't on deny.toml's list of ` +
        "licences, so it can't be in the page",
    );
  });
  return [...new Set(licences)];
}

/** The licences of the icons and of each theme's colours, which are in the page as code of ours. */
export async function copiedLicences(root = ROOT): Promise<string[]> {
  const themes = "design/tokens/themes";
  const names = (await readdir(join(root, themes))).toSorted();
  const copied = [
    ["The icons", "design/icons"],
    ...names.map((name) => [`The colours of ${name}`, `${themes}/${name}`]),
  ];
  return Promise.all(
    copied.map(async ([what = "", folder = ""]) => {
      const file = ["LICENSE", "NOTICE"].find((name) => existsSync(join(root, folder, name)));
      if (file === undefined) throw new Error(`${folder} has neither a LICENSE nor a NOTICE`);
      return `${what} (${folder})\n\n${(await readFile(join(root, folder, file), "utf8")).trim()}`;
    }),
  );
}
