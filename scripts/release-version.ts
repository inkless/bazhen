// `make release-version VERSION=<version>`: writes Bazhen's version everywhere it stands: 0.2.0 or
// 0.2.0-beta.1 for a release, 0.2.1-dev for main between two.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { isMain } from "./is-main.ts";

const NUMBER = String.raw`(?:0|[1-9]\d{0,4})`;
const RELEASED = new RegExp(String.raw`^${NUMBER}(?:\.${NUMBER}){2}(?:-beta\.${NUMBER})?$`);
const BETWEEN = new RegExp(String.raw`^${NUMBER}(?:\.${NUMBER}){2}-dev$`);

/** Whether `version` is one a release may have. */
export const isReleased = (version: string): boolean => RELEASED.test(version);

const WORKSPACE = "Cargo.toml";
/** Where the version stands: in the workspace's Cargo.toml, for the crates that take it from there. */
const IN_WORKSPACE = /(?<=^\[workspace\.package\]\n(?:(?!\[).*\n)*version = ")[^"]+(?="$)/m;
const IN_PACKAGE = /(?<=^ {2}"version": ")[^"]+(?=",$)/m;
/** In a lockfile, for each of `crates`. */
const inLock = (crates: readonly string[]) =>
  new RegExp(String.raw`(?<=^name = "(?:${crates.join("|")})"\nversion = ")[^"]+(?="$)`, "gm");

interface Place {
  readonly file: string;
  readonly pattern: RegExp;
}

/** Each file of the checkout `root` the version stands in, and where in it. */
function places(root: string): Place[] {
  const tracked = (...paths: string[]) =>
    execFileSync("git", ["ls-files", "-z", "--", ...paths], { cwd: root, encoding: "utf8" })
      .split("\0")
      .filter(Boolean);
  const crates = tracked("crates/*/Cargo.toml")
    .map((file) => readFileSync(join(root, file), "utf8"))
    .filter((text) => /^version\.workspace = true$/m.test(text))
    .flatMap((text) => /^name = "([\w-]+)"$/m.exec(text)?.[1] ?? []);
  const locks = tracked("Cargo.lock", "*/Cargo.lock").filter((file) =>
    inLock(crates).test(readFileSync(join(root, file), "utf8")),
  );
  return [
    { file: WORKSPACE, pattern: IN_WORKSPACE },
    { file: "package.json", pattern: IN_PACKAGE },
    { file: "apps/electron/package.json", pattern: IN_PACKAGE },
    ...locks.map((file) => ({ file, pattern: inLock(crates) })),
  ];
}

/** What each file of the checkout `root` says the version is, once for each time it says so. */
export const versions = (root: string): (readonly [file: string, version: string])[] =>
  places(root).flatMap(({ file, pattern }) => {
    const said = readFileSync(join(root, file), "utf8").match(pattern);
    if (said === null) throw new Error(`${file} says no version`);
    return said.map((version) => [file, version] as const);
  });

/** The one version of the checkout `root`. Throws where its files don't agree. */
export function versionIn(root: string): string {
  const said = versions(root);
  const [first, ...others] = new Set(said.map(([, version]) => version));
  if (first !== undefined && others.length === 0) return first;
  const each = said.map(([file, version]) => `${file} says ${version}`);
  throw new Error(`${each.join(", ")}. Give them one: make release-version VERSION=<version>.`);
}

/** Writes `version` in every file of the checkout `root` it stands in, and names them. */
export function setVersion(root: string, version: string): string[] {
  if (!isReleased(version) && !BETWEEN.test(version)) {
    throw new Error(`${JSON.stringify(version)} is no version: 0.2.0, 0.2.0-beta.1 or 0.2.0-dev`);
  }
  return places(root).map(({ file, pattern }) => {
    const path = join(root, file);
    writeFileSync(path, readFileSync(path, "utf8").replace(pattern, version));
    return file;
  });
}

if (isMain(import.meta)) {
  const [version, ...more] = process.argv.slice(2);
  if (version === undefined || version === "" || more.length > 0) {
    console.error("usage: make release-version VERSION=<version>");
    process.exit(2);
  }
  const files = setVersion(fileURLToPath(new URL("..", import.meta.url)), version);
  console.log(`${version} in ${files.join(", ")}`);
}
