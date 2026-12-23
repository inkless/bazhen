import { copyFileSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { afterAll, describe, expect, it } from "vitest";
import { STANDARDS_FILES } from "./standards-lists.ts";
import { STANDARDS_LISTS, readLists } from "./standards.ts";

const REPO = new URL("../standards/", import.meta.url);
const dir = mkdtempSync(join(tmpdir(), "bz-standards-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

/** A folder holding the repository's lists but `left`, with `left` made a folder when `asDir`. */
function listsWithout(left: string, asDir = false): URL {
  const folder = mkdtempSync(join(dir, "lists-"));
  for (const file of Object.keys(STANDARDS_FILES).filter((f) => f !== left))
    copyFileSync(new URL(file, REPO), join(folder, file));
  if (asDir) mkdirSync(join(folder, left));
  return pathToFileURL(`${folder}/`);
}

describe("readLists", () => {
  it("reads the repository's own lists on import", () => {
    expect([
      STANDARDS_LISTS.PRODUCT_CHOKEPOINTS.includes("crates/bazhen-holder/src/guard.rs"),
      "apps/web/src/main.tsx" in STANDARDS_LISTS.COVERED_ELSEWHERE,
    ]).toEqual([true, true]);
  });

  it("refuses a folder that lacks one of the lists", () => {
    expect(() => readLists(listsWithout("tests.toml"))).toThrow("standards/tests.toml is missing.");
  });

  it("throws a list it can't read as it came, not as missing", () => {
    expect(() => readLists(listsWithout("signals.toml", true))).toThrow(/EISDIR/);
  });
});
