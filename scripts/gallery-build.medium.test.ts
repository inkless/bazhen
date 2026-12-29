import { mkdirSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterAll, describe, expect, it } from "vitest";

import { readBuilt, sourceTimes, staleBuild } from "./gallery-build.ts";

const scratch = mkdtempSync(join(tmpdir(), "bz-gallery-build-"));
afterAll(() => rmSync(scratch, { recursive: true, force: true }));

function put(path: string, text = ""): void {
  mkdirSync(dirname(join(scratch, path)), { recursive: true });
  writeFileSync(join(scratch, path), text);
}

describe("staleBuild", () => {
  it("refuses a build that began before a source changed, naming each such source", () => {
    const sources = new Map([
      ["b.tsx", 12],
      ["a.tsx", 11],
      ["old.tsx", 9],
    ]);
    expect(staleBuild(10, sources)).toBe(
      "the gallery's build is older than a.tsx, b.tsx: build it again",
    );
  });

  it("takes a build that began once every source was as it is", () => {
    expect(staleBuild(10, new Map([["a.tsx", 10]]))).toBeUndefined();
  });

  it("refuses to compare a build with no source at all", () => {
    expect(staleBuild(10, new Map())).toBe(
      "no source was found to compare the gallery's build with",
    );
  });
});

describe("sourceTimes", () => {
  it("finds the web's sources at any depth, and nothing made from them", () => {
    for (const path of [
      "apps/web/src/screens/Deep.tsx",
      "apps/web/dist-gallery/gallery.html",
      "apps/web/node_modules/react/index.js",
      "packages/web-ui/src/Button.tsx",
      "packages/web-ui/dist-types/Button.d.ts",
      "scripts/vite-plugins.ts",
      "crates/other.rs",
      "pnpm-lock.yaml",
    ]) {
      put(path);
    }
    utimesSync(join(scratch, "packages/web-ui/src/Button.tsx"), 7, 7);
    const times = sourceTimes(scratch);
    expect([...times.keys()].toSorted()).toEqual([
      "apps/web/src/screens/Deep.tsx",
      "packages/web-ui/src/Button.tsx",
      "pnpm-lock.yaml",
      "scripts/vite-plugins.ts",
    ]);
    expect(times.get("packages/web-ui/src/Button.tsx")).toBe(7000);
  });
});

describe("readBuilt", () => {
  it("reads when the build began and how long it took", () => {
    put("whole/built.json", '{"began":10,"took":2}');
    expect(readBuilt(join(scratch, "whole"))).toEqual({ began: 10, took: 2 });
  });

  it("refuses a stamp that says neither", () => {
    put("half/built.json", '{"began":"today"}');
    expect(() => readBuilt(join(scratch, "half"))).toThrow("doesn't say when the build began");
  });
});
