// The gallery's build as its tests find it: when it began, and whether a source has changed since.

import { readdirSync, readFileSync, statSync } from "node:fs";
import { writeFile } from "node:fs/promises";
import { join, relative, resolve } from "node:path";
import type { Plugin } from "vite";

/** When a build began, in milliseconds since 1970, and how long it took. */
export interface Built {
  began: number;
  took: number;
}

/** Beside the built page. */
const STAMP = "built.json";

/** Leaves in the build's folder when it began and how long it took. */
export const stampBuild = (): Plugin => {
  let dist = "";
  let began = 0;
  return {
    name: "bazhen:stamp-build",
    apply: "build",
    configResolved({ root, build }) {
      dist = resolve(root, build.outDir);
    },
    buildStart() {
      began = Date.now();
    },
    async writeBundle() {
      const built: Built = { began, took: Date.now() - began };
      await writeFile(join(dist, STAMP), JSON.stringify(built));
    },
  };
};

/** What the build in `dist` says of itself. It throws where there is none. */
export function readBuilt(dist: string): Built {
  const built: unknown = JSON.parse(readFileSync(join(dist, STAMP), "utf8"));
  if (
    typeof built === "object" &&
    built !== null &&
    "began" in built &&
    typeof built.began === "number" &&
    "took" in built &&
    typeof built.took === "number"
  ) {
    return { began: built.began, took: built.took };
  }
  throw new Error(`${join(dist, STAMP)} doesn't say when the build began and how long it took`);
}

/** Why a build that began at `began` isn't of `sources`, each a file and when it last changed. */
export function staleBuild(
  began: number,
  sources: ReadonlyMap<string, number>,
): string | undefined {
  if (sources.size === 0) return "no source was found to compare the gallery's build with";
  const newer = [...sources].filter(([, changed]) => changed > began).map(([file]) => file);
  if (newer.length === 0) return undefined;
  return `the gallery's build is older than ${newer.toSorted().join(", ")}: build it again`;
}

/** What the build is made of: the web app, the packages it draws with, and its plugins. */
const SOURCES = ["apps/web", "packages", "scripts", "pnpm-lock.yaml"];
/** What a build, a check or an install makes in those folders. */
const MADE = /^(node_modules|coverage|dist.*|.*\.tsbuildinfo)$/;

/** Each source of the gallery in the repository at `root`, and when it last changed. */
export function sourceTimes(root: string): Map<string, number> {
  const times = new Map<string, number>();
  const add = (path: string) => {
    const stat = statSync(path);
    if (!stat.isDirectory()) {
      times.set(relative(root, path), stat.mtimeMs);
      return;
    }
    for (const name of readdirSync(path)) {
      if (!MADE.test(name)) add(join(path, name));
    }
  };
  for (const source of SOURCES) add(join(root, source));
  return times;
}
