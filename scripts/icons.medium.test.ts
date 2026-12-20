import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { listDrift, parseIcon, readmeIcons, readPin, renderModule, tarFiles } from "./icons.ts";
import { gzipSync } from "node:zlib";

const root = fileURLToPath(new URL("..", import.meta.url));
const dir = join(root, "design/icons");
const names = readdirSync(dir)
  .filter((file) => file.endsWith(".svg"))
  .map((file) => file.slice(0, -4))
  .toSorted();
const read = (file: string) => readFileSync(join(dir, file), "utf8");

describe("design/icons", () => {
  it("holds the files the web's generated module is written from", () => {
    const module = renderModule(
      Object.fromEntries(names.map((name) => [name, parseIcon(name, read(`${name}.svg`))])),
    );
    expect(readFileSync(join(root, "packages/web-ui/src/icons.generated.tsx"), "utf8")).toBe(
      module,
    );
  });

  it("is listed in its README, and the README lists nothing else", () => {
    expect(names.length).toBeGreaterThan(0);
    expect(listDrift(readmeIcons(read("README.md")), names)).toEqual({ missing: [], extra: [] });
  });

  it("pins a release, and carries its ISC and MIT notices", () => {
    expect(typeof readPin(read("lucide.json"))).toBe("object");
    const licence = read("LICENSE");
    expect(licence).toMatch(/^ISC License/);
    expect(licence).toContain("The MIT License (MIT)");
  });
});

/** A one-file ustar archive, as npm writes one, gzipped. */
function tarball(path: string, content: string): Uint8Array {
  const header = Buffer.alloc(512);
  header.write(path, 0);
  header.write(`${content.length.toString(8).padStart(11, "0")}\0`, 124);
  header.write("0", 156);
  const body = Buffer.alloc(Math.ceil(content.length / 512) * 512);
  body.write(content);
  return gzipSync(Buffer.concat([header, body, Buffer.alloc(1024)]));
}

describe("tarFiles", () => {
  it("reads a file's path and bytes", () => {
    const files = tarFiles(tarball("package/icons/x.svg", "<svg/>"));
    expect([...files.keys()]).toEqual(["package/icons/x.svg"]);
    expect(files.get("package/icons/x.svg")?.toString()).toBe("<svg/>");
  });
});
