// The last step of `make release-archive` (scripts/release-archive.sh): puts a release's four
// programs, who installed them and their licences in one archive,
// `node scripts/release-archive.ts <folder> <system> <licences> <program>...`, in that folder, and
// says where. The same files at the same commit give the same bytes.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import { isMain } from "./is-main.ts";
import { type TarFile, tarred } from "./tar.ts";

const ROOT = fileURLToPath(new URL("../", import.meta.url));
const PROGRAMS = "bazhen bazhen-daemon bazhen-holder bazhen-hook";

/**
 * The archive's name, by what the `bazhen` in it `said` to --version, for `system`. Only a version
 * between releases says its commit, so one of a release, a beta too, may not have `changed` files.
 */
export function archiveName(said: string, system: string, changed: boolean): string {
  const [, version, dev, commit] =
    /^bazhen (\d+\.\d+\.\d+(?:-beta\.\d+|(-dev)(\+[\w-]+)?)?)\n$/.exec(said) ?? [];
  if (version === undefined) throw new Error(`${JSON.stringify(said)} isn't a version`);
  if (dev !== undefined && commit === undefined) throw new Error(`${version} names no commit`);
  if (dev === undefined && changed) {
    throw new Error(`This would be the release ${version}, and the checkout has changed files.`);
  }
  return `bazhen-${version}-${system}`;
}

if (isMain(import.meta)) {
  const [folder, system, licences, ...programs] = process.argv.slice(2);
  const [bazhen] = programs;
  const names = programs.map((program) => basename(program)).join(" ");
  if (
    folder === undefined ||
    system === undefined ||
    licences === undefined ||
    bazhen === undefined ||
    names !== PROGRAMS
  ) {
    console.error(
      `usage: node scripts/release-archive.ts <folder> <system> <licences> <${PROGRAMS}>`,
    );
    process.exit(2);
  }
  const git = (...args: string[]) => execFileSync("git", args, { cwd: ROOT, encoding: "utf8" });
  const name = archiveName(
    execFileSync(bazhen, ["--version"], { encoding: "utf8" }),
    system,
    git("status", "--porcelain", "--untracked-files=no") !== "",
  );
  const files: TarFile[] = [
    ...programs.map((program) => ({
      name: `${name}/${basename(program)}`,
      mode: 0o755,
      data: readFileSync(program),
    })),
    { name: `${name}/install.json`, mode: 0o644, data: Buffer.from('{"by": "archive"}\n') },
    { name: `${name}/licences.txt`, mode: 0o644, data: readFileSync(licences) },
  ];
  const archive = gzipSync(tarred(files, Number(git("log", "-1", "--format=%ct"))), { level: 9 });
  const to = join(folder, `${name}.tar.gz`);
  writeFileSync(to, archive);
  console.log(`${to}: ${archive.length} bytes`);
}
