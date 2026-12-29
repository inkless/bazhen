// The last step of `make release-archive` (scripts/release-archive.sh): puts a release's four
// programs, who installed them and their licences in one archive,
// `node scripts/release-archive.ts <system> <licences> <program>...`, in target/archive/, and says
// where. The same files at the same commit give the same bytes.
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import { isMain } from "./is-main.ts";
import { type TarFile, tarred } from "./tar.ts";

const ROOT = fileURLToPath(new URL("../", import.meta.url));
const TO = join(ROOT, "target/archive");
const PROGRAMS = "bazhen bazhen-daemon bazhen-holder bazhen-hook";

/**
 * The archive's name, by what the `bazhen` in it `said` to --version, for `system`. Only a version
 * between releases says its commit, so one of a release may not have `changed` files.
 */
export function archiveName(said: string, system: string, changed: boolean): string {
  const [, version, dev, commit] = /^bazhen (\d+\.\d+\.\d+(-dev)?(\+[\w-]+)?)\n$/.exec(said) ?? [];
  if (version === undefined) throw new Error(`${JSON.stringify(said)} isn't a version`);
  if (dev !== undefined && commit === undefined) throw new Error(`${version} names no commit`);
  if (dev === undefined && changed) {
    throw new Error(`This would be the release ${version}, and the checkout has changed files.`);
  }
  return `bazhen-${version}-${system}`;
}

if (isMain(import.meta)) {
  const [system, licences, ...programs] = process.argv.slice(2);
  const [bazhen] = programs;
  const names = programs.map((program) => basename(program)).join(" ");
  if (
    system === undefined ||
    licences === undefined ||
    bazhen === undefined ||
    names !== PROGRAMS
  ) {
    console.error(`usage: node scripts/release-archive.ts <system> <licences> <${PROGRAMS}>`);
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
  // One archive at a time, so nobody tries an older one.
  rmSync(TO, { recursive: true, force: true });
  mkdirSync(TO, { recursive: true });
  writeFileSync(join(TO, `${name}.tar.gz`), archive);
  console.log(`${join(TO, `${name}.tar.gz`)}: ${archive.length} bytes`);
}
