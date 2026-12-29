// The licences of all that is in a release, for its `licences.txt`:
// `node scripts/licences.ts <system> <daemon> <file>` writes those of Bazhen, of the page in <daemon>, of
// the crates in the programs for <system>, by the lockfile, and of Rust's own library. It stops at a
// crate that brings no text. Which licences a crate may have is `make deny`'s to say.
//
// It can't see code inside a crate that isn't the crate's own: that is SQLite, in the public domain.
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { isMain } from "./is-main.ts";
import { packsIn, unpacked } from "./page-pack.ts";
import { LICENCES } from "./vite-plugins.ts";

const ROOT = fileURLToPath(new URL("../", import.meta.url));

export const SYSTEMS = [
  "x86_64-unknown-linux-gnu",
  "aarch64-unknown-linux-gnu",
  "aarch64-apple-darwin",
] as const;

/** The packages of a release's programs, with the features each is built with. */
const PROGRAMS: readonly (readonly string[])[] = [
  ["bazhen"],
  ["bazhen-daemon-bin", "--features", "packed-page"],
  ["bazhen-holder"],
  ["bazhen-hook"],
];

/** The text of each crate that brings none, by its version: licences/README.md. */
const KEPT: Readonly<Record<string, string>> = {
  "graviola 0.4.1": "licences/graviola/LICENSE",
};

const LICENCE_FILE = /^\.?(?:licen[cs]e|copying|copyright|unlicen[cs]e|notice)/i;

const RULE = `\n\n${"-".repeat(80)}\n\n`;

export interface Licensed {
  readonly name: string;
  readonly texts: readonly string[];
}

const cargo = (...args: string[]) =>
  execFileSync("cargo", args, { cwd: ROOT, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });

/** The crates `tree`, a list of cargo tree's, names, but this repository's, which have a path. */
export function cratesIn(tree: string): string[] {
  const named = [...tree.matchAll(/^(\S+) v(\S+)(?: \(proc-macro\))?(?: \(\*\))?$/gm)];
  return [...new Set(named.map(([, name, version]) => `${name} ${version}`))];
}

/** Every licence text in `folder`, those in a folder of licences too, and the one `named` if any. */
function textsIn(folder: string, named: unknown): string[] {
  const files = readdirSync(folder, { withFileTypes: true })
    .filter((entry) => LICENCE_FILE.test(entry.name))
    .flatMap((entry) =>
      entry.isDirectory()
        ? readdirSync(join(folder, entry.name)).map((name) => join(entry.name, name))
        : [entry.name],
    );
  const all = new Set([...files.toSorted(), ...(typeof named === "string" ? [named] : [])]);
  return [...all].map((file) => readFileSync(join(folder, file), "utf8"));
}

/** Each crate in the programs for `system`, with its texts, `kept` for those that bring none. */
export function crateLicences(system: string, kept = KEPT): Licensed[] {
  const crates = new Set(
    PROGRAMS.flatMap((program) =>
      cratesIn(
        cargo(
          "tree",
          "--locked",
          "--edges",
          "normal",
          "--target",
          system,
          "--prefix",
          "none",
          "--format",
          "{p}",
          "--package",
          ...program,
        ),
      ),
    ),
  );
  const { packages }: { packages: Record<string, unknown>[] } = JSON.parse(
    cargo("metadata", "--locked", "--format-version", "1"),
  );
  const found = packages
    .map((made) => ({ made, id: `${String(made["name"])} ${String(made["version"])}` }))
    .filter(({ id }) => crates.has(id));
  if (found.length !== crates.size) throw new Error("cargo metadata lacks a crate of cargo tree's");
  return found
    .toSorted((a, b) => (a.id < b.id ? -1 : 1))
    .map(({ made, id }) => {
      const texts = textsIn(dirname(String(made["manifest_path"])), made["license_file"]);
      const ours = kept[id];
      if (texts.length === 0 && ours !== undefined)
        texts.push(readFileSync(join(ROOT, ours), "utf8"));
      if (texts.length === 0) {
        throw new Error(
          `${id} brings no licence text. Put its maker's in licences/, unchanged, and name it with ` +
            "this version in KEPT (scripts/licences.ts), or look again at the one that is there.",
        );
      }
      return { name: `${id} (${String(made["license"])})`, texts };
    });
}

/** Each text of `licensed` once, under the names of all it is for. */
export function listed(licensed: readonly Licensed[]): string {
  const names = new Map<string, string[]>();
  for (const { name, texts } of licensed)
    for (const text of new Set(texts.map((t) => t.trim())))
      names.set(text, [...(names.get(text) ?? []), name]);
  return [...names].map(([text, all]) => `${all.join("\n")}\n\n${text}`).join(RULE);
}

const ENTITIES: Readonly<Record<string, string>> = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  copy: "©",
  nbsp: " ",
};

/** A tag with its name, a character by its number or its name, or what stands between them. */
const HTML = /<(\/?[a-z!][^\s>]*)[^>]*>|&#(x?)([\da-f]+);|&([a-z]+);|[^<&]+|[<&]/gi;

/** What `html` says, without its tags and its head, read once from its start to its end. */
export function asText(html: string): string {
  let text = "";
  let inHead = false;
  for (const [whole, tag, hex, number, name] of html.matchAll(HTML)) {
    if (tag !== undefined) {
      if (tag === "head" || tag === "/head") inHead = tag === "head";
    } else if (inHead) {
      continue;
    } else if (number !== undefined) {
      text += String.fromCodePoint(Number.parseInt(number, hex === "" ? 10 : 16));
    } else {
      text += (name === undefined ? undefined : ENTITIES[name]) ?? whole;
    }
  }
  return text
    .replaceAll(/[ \t]+$/gm, "")
    .replaceAll(/\n{3,}/g, "\n\n")
    .trim();
}

/** The licences of Rust's own library, which is in every program, as its toolchain brings them. */
export function rustLicences(): string {
  const root = execFileSync("rustc", ["--print", "sysroot"], {
    cwd: ROOT,
    encoding: "utf8",
  }).trim();
  return asText(readFileSync(join(root, "share/doc/rust/COPYRIGHT-library.html"), "utf8"));
}

/** The licences in the page `daemon` carries: of its packages, icons and colours, then of its fonts. */
function pageLicences(daemon: Buffer): string {
  const [pack] = packsIn(daemon);
  if (pack === undefined) throw new Error("The daemon carries no page.");
  const files = unpacked(pack);
  const own = files.get(LICENCES);
  const fonts = [...files].filter(([name]) => /^fonts\/.*\.txt$/.test(name));
  if (own === undefined || fonts.length === 0) throw new Error("The page lacks its licences.");
  return [own, ...fonts.map(([, text]) => text)]
    .map((text) => text.toString("utf8").trim())
    .join(RULE);
}

const part = (title: string, text: string) =>
  `${"=".repeat(80)}\n${title}\n${"=".repeat(80)}\n\n${text}\n`;

function licences(system: string, daemon: Buffer): string {
  const ours = ["LICENSE-MIT", "LICENSE-APACHE"].map((file) =>
    readFileSync(join(ROOT, file), "utf8").trim(),
  );
  return [
    part("Bazhen, under either of these, as you choose", ours.join(RULE)),
    part("What Bazhen's page is made with", pageLicences(daemon)),
    part("What Bazhen's programs are made with", listed(crateLicences(system))),
    part("Rust's own library, which is in each program", rustLicences()),
  ].join("\n");
}

if (isMain(import.meta)) {
  const [system, daemon, to, ...more] = process.argv.slice(2);
  if (system === undefined || daemon === undefined || to === undefined || more.length > 0) {
    console.error("usage: node scripts/licences.ts <system> <daemon> <file>");
    process.exit(2);
  }
  writeFileSync(to, licences(system, readFileSync(daemon)));
}
