// What becomes of the Mac's .dmg once scripts/sign-mac.sh has signed it. On a Mac:
//
//   node scripts/signed-files.ts pack <signed .dmg> <unsigned> <out>
//
// `unsigned` is the folder with `archive/` and `desktop/` as they were built. It looks that signing
// changed nothing but signatures, and makes `out` like it: the .dmg, a .zip of its app, and the archive
// with the app's four programs.
//
//   GH_TOKEN=… GITHUB_REPOSITORY=… GITHUB_RUN_ID=… node scripts/signed-files.ts heard <signed .dmg>
//
// looks whether the public log of the job `sign` names who the certificate is for. It says yes or no.
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  copyFileSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  readlinkSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { filesAt } from "./builder-traces.ts";
import { isMain } from "./is-main.ts";
import { isMacProgram, unsigned } from "./mac-programs.ts";

const PROGRAMS = ["bazhen", "bazhen-daemon", "bazhen-holder", "bazhen-hook"];
/** What signing adds or writes anew: each part's list of what it holds, and Apple's ticket. */
const SIGNATURES = /(^|\/)_CodeSignature\/CodeResources$|^Bazhen\.app\/Contents\/CodeResources$/;
/** What a Mac itself keeps on a disk. */
const A_MACS = /^\.(fseventsd|Trashes)(\/|$)/;

/** What `folder` holds; but for who signed it, unless `isExact`. */
function contentsOf(folder: string, isExact: boolean): Map<string, string> {
  const is = (file: string) => {
    const stat = lstatSync(file);
    if (stat.isSymbolicLink()) return `leads to ${readlinkSync(file)}`;
    const data = readFileSync(file);
    const bare = !isExact && isMacProgram(data) ? unsigned(data) : data;
    return `${(stat.mode & 0o777).toString(8)} ${createHash("sha256").update(bare).digest("hex")}`;
  };
  const files = filesAt(folder).map((file) => [relative(folder, file), file] as const);
  return new Map(
    files
      .filter(([path]) => !A_MACS.test(path) && (isExact || !SIGNATURES.test(path)))
      .map(([path, file]) => [path, is(file)]),
  );
}

/** The files in which the folders `one` and `other` differ; by more than who signed them, unless `isExact`. */
export function changes(one: string, other: string, isExact = false): string[] {
  const [ones, others] = [contentsOf(one, isExact), contentsOf(other, isExact)];
  if (ones.size === 0) throw new Error(`${one} is empty`);
  return [...new Set([...ones.keys(), ...others.keys()])]
    .filter((path) => ones.get(path) !== others.get(path))
    .toSorted();
}

/** `text` in small letters, without their accents. */
const plain = (text: string) => text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/**
 * Whether `log` names who a certificate is for, by codesign's `line` of it: the whole name, a part of
 * it with four letters or more as a word, the team, or the name as base64.
 */
export function isNamed(log: string, line: string): boolean {
  const [, name, team] = /^Authority=Developer ID Application: (.+) \((\w+)\)$/m.exec(line) ?? [];
  if (name === undefined || team === undefined)
    throw new Error("It isn't signed by a Developer ID");
  const text = plain(log);
  const words = new Set(text.split(/[^\p{L}\p{N}]+/u));
  const parts = plain(name).split(/[^\p{L}]+/u);
  return (
    text.includes(plain(name)) ||
    text.includes(plain(team)) ||
    parts.some((part) => part.length > 3 && words.has(part)) ||
    log.includes(
      Buffer.from(name)
        .toString("base64")
        .replace(/.{0,3}=*$/, ""),
    )
  );
}

/** The logs of all the times that the job `name` of this run ran, as anybody can read them. */
async function logsOf(name: string): Promise<string[]> {
  const { GH_TOKEN, GITHUB_REPOSITORY, GITHUB_RUN_ID } = process.env;
  const api = `https://api.github.com/repos/${GITHUB_REPOSITORY}/actions`;
  const get = async (path: string) => {
    const got = await fetch(`${api}/${path}`, { headers: { authorization: `Bearer ${GH_TOKEN}` } });
    // A log that was deleted.
    if (got.status === 410) return "";
    if (!got.ok) throw new Error(`GitHub answers ${got.status} to ${path}`);
    return got.text();
  };
  const { jobs } = JSON.parse(await get(`runs/${GITHUB_RUN_ID}/jobs?filter=all&per_page=100`));
  const ran = jobs.filter(
    (job: { name: string; conclusion: string | null }) =>
      job.name === name && job.conclusion !== "skipped",
  );
  if (ran.length === 0) throw new Error(`This run has no job ${name}`);
  return Promise.all(ran.map(({ id }: { id: number }) => get(`jobs/${id}/logs`)));
}

const run = (program: string, ...args: string[]) =>
  execFileSync(program, args, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });

/** Does `look` with what is in the .dmg `file`. */
function within<T>(file: string, look: (volume: string) => T): T {
  const volume = mkdtempSync(join(tmpdir(), "signed."));
  run("hdiutil", "attach", file, "-readonly", "-nobrowse", "-noautoopen", "-mountpoint", volume);
  try {
    return look(volume);
  } finally {
    run("hdiutil", "detach", volume, "-force");
  }
}

function need(found: readonly string[], what: string): void {
  if (found.length > 0) throw new Error(`${what}:\n${found.join("\n")}`);
}

const the = (folder: string, end: string): string => {
  const [name, ...more] = readdirSync(folder).filter((one) => one.endsWith(end));
  if (name === undefined || more.length > 0) throw new Error(`${folder} has to hold one ${end}`);
  return join(folder, name);
};

function pack(signed: string, built: string, out: string): void {
  const [archive, desktop] = [join(out, "archive"), join(out, "desktop")];
  for (const folder of [archive, desktop]) mkdirSync(folder, { recursive: true });
  const before = the(join(built, "archive"), ".tar.gz");
  const work = mkdtempSync(join(tmpdir(), "signed."));
  run("tar", "-xzf", before, "-C", work, "--strip-components=1");
  within(signed, (volume) => {
    const unlike = within(the(join(built, "desktop"), ".dmg"), (old) => changes(old, volume));
    need(unlike, "Signing changed more than signatures");
    const app = join(volume, "Bazhen.app");
    const zip = join(desktop, basename(the(join(built, "desktop"), ".zip")));
    run("ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", app, zip);
    const unzipped = join(work, "zip");
    run("ditto", "-x", "-k", zip, unzipped);
    run("codesign", "--verify", "--deep", "--strict", join(unzipped, "Bazhen.app"));
    need(changes(app, join(unzipped, "Bazhen.app"), true), "The .zip's app isn't the .dmg's");
    const programs = PROGRAMS.map((name) => join(app, "Contents/Resources/bazhen", name));
    const packer = fileURLToPath(new URL("release-archive.ts", import.meta.url));
    const licences = join(work, "licences.txt");
    run(process.execPath, packer, archive, "aarch64-apple-darwin", licences, ...programs);
    need(
      basename(the(archive, ".tar.gz")) === basename(before) ? [] : readdirSync(archive),
      `The archive isn't named ${basename(before)}`,
    );
  });
  copyFileSync(signed, join(desktop, basename(signed)));
  for (const folder of [archive, desktop]) console.log(readdirSync(folder).join("\n"));
}

if (isMain(import.meta)) {
  const [what, signed, built, out] = process.argv.slice(2);
  if (what === "pack" && signed !== undefined && built !== undefined && out !== undefined) {
    pack(signed, built, out);
  } else if (what === "heard" && signed !== undefined) {
    // On its error output, which goes nowhere else.
    const { stderr } = spawnSync("codesign", ["-d", "-vvv", signed], { encoding: "utf8" });
    const logs = await logsOf("sign");
    if (logs.some((log) => isNamed(log, stderr))) {
      console.error("The log of `sign` names who the certificate is for. Delete that log at once.");
      process.exitCode = 1;
    } else console.log(`${logs.length} logs of \`sign\` name nobody`);
  } else {
    console.error(
      "usage: node scripts/signed-files.ts pack <signed .dmg> <unsigned> <out>\n" +
        "       node scripts/signed-files.ts heard <signed .dmg>",
    );
    process.exitCode = 2;
  }
}
