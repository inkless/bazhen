import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { siteFailures } from "./site-check.ts";

const SITE = fileURLToPath(new URL("../site/", import.meta.url));

describe("the homepage in site/", () => {
  it("resolves, describes its images, reads clearly and stays in budget", () => {
    const files = new Map<string, Uint8Array>(
      readdirSync(SITE, { recursive: true, withFileTypes: true })
        .filter((entry) => entry.isFile())
        .map((entry) => {
          const path = join(entry.parentPath, entry.name);
          return [relative(SITE, path), readFileSync(path)];
        }),
    );
    expect(siteFailures(files)).toEqual([]);
  });
});
