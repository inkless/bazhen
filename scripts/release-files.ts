// The files of a release, once they are built. On each system `node scripts/release-files.ts list
// <folder>...` prints what is in the folders. `... gather <out> <list>...` holds all the lists to what
// a release has to have, and writes the rest of it into the folder `out`: latest.json, SHA256SUMS, the
// release's text and how it is marked. docs/upgrades.md says who reads them.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { PROTOCOL_FILE, protocolVersion } from "./holder-major.ts";
import { isMain } from "./is-main.ts";
import { markOf } from "./release-mark.ts";
import { newsOf, notesFile } from "./release-notes.ts";

const ROOT = fileURLToPath(new URL("../", import.meta.url));
const SYSTEMS = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "aarch64-apple-darwin"];
const HELD = [
  "bazhen",
  "bazhen-daemon",
  "bazhen-holder",
  "bazhen-hook",
  "install.json",
  "licences.txt",
];
/** As `bazhen update` takes one: ARCHIVE_MAX in crates/bazhen-install/src/release.rs. */
const ARCHIVE_MAX = 200 * 1024 * 1024;

export interface Listed {
  readonly name: string;
  readonly size: number;
  readonly sha256: string;
  /** What an archive holds, each with its folder. */
  readonly holds?: readonly string[];
}

/** The files the release `version` is made of, but for what `gather` writes. */
export const filesOf = (version: string): string[] => [
  ...SYSTEMS.map((system) => `bazhen-${version}-${system}.tar.gz`),
  ...["amd64", "arm64"].map((arch) => `bazhen-desktop_${version}_${arch}.deb`),
  ...["x86_64", "arm64"].map((arch) => `Bazhen-${version}-${arch}.AppImage`),
  ...["dmg", "zip"].map((kind) => `Bazhen-${version}-arm64.${kind}`),
];

/** What keeps `files` from being the release `version`. */
export function setFailures(version: string, files: readonly Listed[]): string[] {
  const wanted = filesOf(version);
  const count = (name: string) => files.filter((file) => file.name === name).length;
  return [
    ...wanted.filter((name) => count(name) === 0).map((name) => `${name} is missing`),
    ...wanted.filter((name) => count(name) > 1).map((name) => `${name} is there more than once`),
    ...files
      .filter(({ name }) => !wanted.includes(name))
      .map(({ name }) => `${name} is no file of it`),
    ...files.filter(({ size }) => size === 0).map(({ name }) => `${name} is empty`),
    ...files.filter(({ name }) => name.endsWith(".tar.gz")).flatMap(archiveFailures),
  ];
}

function archiveFailures({ name, size, holds = [] }: Listed): string[] {
  const folder = basename(name, ".tar.gz");
  const held = holds.toSorted().join(", ");
  const wanted = HELD.map((file) => `${folder}/${file}`).join(", ");
  return [
    ...(held === wanted ? [] : [`${name} holds ${held || "nothing"}, not ${wanted}`]),
    ...(size <= ARCHIVE_MAX ? [] : [`${name} has ${size} bytes, more than an update takes`]),
  ];
}

/** `SHA256SUMS`, as `sha256sum` prints it. */
export const sumsOf = (files: readonly Listed[]): string =>
  files.map(({ sha256, name }) => `${sha256}  ${name}\n`).join("");

/** The file `path` as a list has it. */
export function listed(path: string): Listed {
  const data = readFileSync(path);
  const name = basename(path);
  const file = { name, size: data.length, sha256: createHash("sha256").update(data).digest("hex") };
  if (!name.endsWith(".tar.gz")) return file;
  const holds = execFileSync("tar", ["-tzf", path], { encoding: "utf8" })
    .split("\n")
    .filter(Boolean);
  return { ...file, holds };
}

/** The version `bazhen-<version>-<system>.tar.gz` among `files` is of. */
export function versionOfFiles(files: readonly Listed[]): string {
  const [, version] =
    files
      .map(({ name }) => /^bazhen-(\d.*)-x86_64-unknown-linux-gnu\.tar\.gz$/.exec(name))
      .find(Boolean) ?? [];
  if (version === undefined)
    throw new Error("There is no archive for Linux on x86-64 to name it by");
  return version;
}

/** The number a build between releases, `0.2.0-dev+<commit>`, is tried as; a release's is its own. */
export const numberOf = (version: string): string => version.replace(/-dev(?:\+.*)?$/, "");

interface Told {
  readonly date: string;
  readonly commit: string;
  readonly repository: string;
  /** The tags of the releases that are out. */
  readonly out: readonly string[];
}

/** Writes what is still missing of the release made of `files` into the folder `out`. */
export function gather(root: string, out: string, files: readonly Listed[], told: Told): string {
  const built = versionOfFiles(files);
  const failures = setFailures(built, files);
  if (failures.length > 0) throw new Error(failures.join("\n"));
  const version = numberOf(built);
  const notes = join(root, notesFile(version));
  // A trial of the files between releases has no notes yet.
  const text =
    built !== version && !existsSync(notes) ? "- A trial.\n" : readFileSync(notes, "utf8");
  const [major] = protocolVersion(readFileSync(join(root, PROTOCOL_FILE), "utf8")).split(".");
  const latest = { version, date: told.date, news: newsOf(text), holder: `${major}.0` };
  mkdirSync(out, { recursive: true });
  writeFileSync(join(out, "latest.json"), `${JSON.stringify(latest, null, 2)}\n`);
  writeFileSync(join(out, "SHA256SUMS"), sumsOf([...files, listed(join(out, "latest.json"))]));
  const proof = `Built from ${told.commit}. To see that a file is from here: \`gh attestation verify <file> --repo ${told.repository}\`.`;
  writeFileSync(join(out, "text.md"), `${text.trimEnd()}\n\n${proof}\n`);
  writeFileSync(join(out, "mark.json"), `${JSON.stringify(markOf(`v${version}`, told.out))}\n`);
  return version;
}

if (isMain(import.meta)) {
  const [what, ...rest] = process.argv.slice(2);
  const [out, ...lists] = rest;
  const repository = process.env["GITHUB_REPOSITORY"];
  if (what === "list" && out !== undefined) {
    const files = rest.flatMap((folder) =>
      readdirSync(folder)
        .toSorted()
        .map((name) => listed(join(folder, name))),
    );
    console.log(JSON.stringify(files, null, 2));
  } else if (
    what === "gather" &&
    out !== undefined &&
    lists.length > 0 &&
    repository !== undefined
  ) {
    const run = (program: string, ...args: string[]) =>
      execFileSync(program, args, { cwd: ROOT, encoding: "utf8" }).trim();
    const query = ".[] | select(.draft | not) | .tag_name";
    const version = gather(
      ROOT,
      out,
      lists.flatMap((list) => JSON.parse(readFileSync(list, "utf8"))),
      {
        date: new Date().toISOString().slice(0, 10),
        commit: run("git", "rev-parse", "HEAD"),
        repository,
        out: run(
          "gh",
          "api",
          "--paginate",
          `repos/${repository}/releases?per_page=100`,
          "--jq",
          query,
        ).split("\n"),
      },
    );
    // As every installed Bazhen reads it: one field that isn't of its form, and none hears of the version.
    const cargo = [
      "run",
      "--quiet",
      "--locked",
      "-p",
      "bazhen-protocol",
      "--example",
      "read_latest",
    ];
    const read = run("cargo", ...cargo, "--", resolve(out, "latest.json"));
    if (read !== version) throw new Error(`latest.json reads as ${read}, and this is ${version}`);
    console.log(`${version}: ${lists.length} lists hold all its files, and ${out} the rest`);
  } else {
    console.error(
      "usage: node scripts/release-files.ts list <folder>...\n" +
        "       GITHUB_REPOSITORY=<owner/name> node scripts/release-files.ts gather <out> <list>...",
    );
    process.exitCode = 2;
  }
}
