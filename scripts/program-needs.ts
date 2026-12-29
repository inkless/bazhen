// What a built program asks of the Linux it runs on: `node scripts/program-needs.ts <program>...`
// fails where one asks for a glibc newer than the oldest system a release is for, or for a library
// that a bare system may not have.
import { execFileSync } from "node:child_process";
import { basename } from "node:path";
import { isMain } from "./is-main.ts";

/** The glibc of Ubuntu 22.04, the oldest system a release runs on. */
const OLDEST = [2, 34] as const;

/** What comes with glibc and gcc's runtime, on every system. */
const EVERYWHERE =
  /^(?:lib(?:c|m)\.so\.6|libgcc_s\.so\.1|ld-linux-(?:x86-64\.so\.2|aarch64\.so\.1))$/;

const OLD_ENOUGH = `the oldest system a release is for has ${OLDEST.join(".")}`;

function isOldEnough(version: string): boolean {
  const parts = version.split(".").map(Number);
  if (parts.some(Number.isNaN)) return false;
  for (const [i, part] of parts.entries()) {
    const most = OLDEST[i] ?? 0;
    if (part !== most) return part < most;
  }
  return true;
}

/** Why the program `name` won't run everywhere, by what `readelf --dynamic --version-info` says. */
export function needsFailures(name: string, read: string): string[] {
  const libraries = [...read.matchAll(/\(NEEDED\).*\[(.*)\]/g)].flatMap(
    ([, library]) => library ?? [],
  );
  const versions = [...read.matchAll(/\bName: GLIBC_(\S+) +Flags:/g)].flatMap(
    ([, version]) => version ?? [],
  );
  if (versions.length === 0) return [`${name} names no version of glibc, so it can't be judged`];
  return [
    ...versions
      .filter((version) => !isOldEnough(version))
      .map((version) => `${name} asks for GLIBC_${version}, and ${OLD_ENOUGH}`),
    ...libraries
      .filter((library) => !EVERYWHERE.test(library))
      .map((library) => `${name} asks for the library ${library}, which a system may not have`),
  ];
}

if (isMain(import.meta)) {
  const programs = process.argv.slice(2);
  if (programs.length === 0) {
    console.error("usage: node scripts/program-needs.ts <program>...");
    process.exit(2);
  }
  const failures = programs.flatMap((program) =>
    needsFailures(
      basename(program),
      execFileSync("readelf", ["--wide", "--dynamic", "--version-info", program], {
        encoding: "utf8",
        env: { ...process.env, LC_ALL: "C" },
        maxBuffer: 64 * 1024 * 1024,
      }),
    ),
  );
  if (failures.length > 0) {
    console.error(`Not for every Linux:\n${failures.map((f) => `  - ${f}`).join("\n")}`);
    process.exit(1);
  }
}
