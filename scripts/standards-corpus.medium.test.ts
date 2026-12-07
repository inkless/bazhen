// Each corpus family's live lists, read from the call graph of the files its check function sits
// in: a family that reads a list it doesn't declare would let a case leave the list out of its
// uses. Medium, since it reads those files and the modules they import.

import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { FAMILIES } from "./standards-corpus.ts";
import { type Graph, liveLists, topLevel, unfollowed } from "./standards-walk.ts";

/** The files the families' functions sit in, beside this one. */
const SOURCES = ["check-standards.ts", "signal-paths.ts"];

/** Each family whose live lists in `graph` aren't the lists it declares. */
function undeclared(graph: Graph): string[] {
  return Object.entries(FAMILIES).flatMap(([family, { run, lists }]) => {
    const read = liveLists(graph, run.name);
    const c = {
      family,
      name: "c",
      uses: [],
      args: {},
      files: {},
      own: {},
      findings: [],
      patterns: {},
    };
    const declared = [...(lists?.(c) ?? [])].toSorted();
    return read.join() === declared.join()
      ? []
      : [`${family} reads [${read.join(", ")}] live but declares [${declared.join(", ")}]`];
  });
}

const fromDisk = (url: URL) => readFileSync(url, "utf8");
let built: Graph | undefined;
/** The graph of SOURCES as the repository holds them, built once. */
const repository = () =>
  (built ??= topLevel(
    Object.fromEntries(SOURCES.map((f) => [f, fromDisk(new URL(f, import.meta.url))])),
  ));

describe("FAMILIES' lists", () => {
  it("declares each list a family's function reads live, so its cases must name it", () => {
    expect(undeclared(repository())).toEqual([]);
  });

  it("reads STANDARDS_LISTS in no module the check functions' files import", () => {
    const roots = Object.fromEntries(SOURCES.map((f) => [f, new URL(f, import.meta.url)]));
    expect(unfollowed(roots, fromDisk, repository())).toEqual([]);
  });
});
