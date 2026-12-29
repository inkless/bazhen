import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { drift } from "./protocol-schema.ts";
import { covers, load } from "./token-source.ts";
import { RUST_OUT } from "./tokens-rust.ts";
import { WEB_PUBLIC } from "./web-public.ts";
import {
  CSS_OUT,
  fontFolders,
  type FontFolder,
  hexFills,
  outputs,
  pinOf,
  RESOLVER,
  sourceOf,
  tokenFiles,
} from "./tokens.ts";

const root = fileURLToPath(new URL("../", import.meta.url));
const read = (path: string) => readFileSync(join(root, path), "utf8");
const dir = RESOLVER.slice(0, RESOLVER.lastIndexOf("/") + 1);
const list = () => tokenFiles(root);
/** Reads `files` in place of what is committed. */
const reading = (files: Record<string, string>) => (path: string) => files[path] ?? read(path);
const coloursIn = (svg: string) =>
  new Set(svg.match(/#[0-9a-f]{6}\b/gi)?.map((h) => h.toLowerCase()));
/** The colours of a PNG that keeps them in a palette, which is the one place it can take one from. */
function paletteOf(png: Buffer): Set<string> {
  // After the signature, each chunk is its data's length, its name, the data and a checksum.
  for (let at = 8; at < png.length; at += 12 + png.readUInt32BE(at)) {
    if (png.toString("latin1", at + 4, at + 8) !== "PLTE") continue;
    const data = png.subarray(at + 8, at + 8 + png.readUInt32BE(at));
    return new Set(
      data
        .toString("hex")
        .match(/.{6}/g)
        ?.map((hex) => `#${hex}`),
    );
  }
  throw new Error("a PNG without a palette");
}
/** The colours an icon of ours, an SVG or a PNG, is drawn in. */
const drawnIn = (icon: string) =>
  icon.endsWith(".png") ? paletteOf(readFileSync(join(root, icon))) : coloursIn(read(icon));

describe("the committed token source", () => {
  it("makes exactly the committed outputs", () => {
    for (const [path, text] of Object.entries(outputs(sourceOf(read, list), fontFolders(root)))) {
      expect({ path, text }).toEqual({ path, text: read(path) });
    }
  });

  it("gives every type role a line of whole pixels, as a length no minifier can round", () => {
    const declared = /--typography-(?![a-z-]*letter-spacing)[a-z-]+: .*/g;
    const roles = [...read(CSS_OUT).matchAll(declared)].map(([role]) => role);
    expect(roles.length).toBeGreaterThan(0);
    for (const role of roles) {
      expect(role).toMatch(/rem\/[\d.]+rem /);
      const [, afterSize] = role.split("/");
      expect({ role, part: (Number.parseFloat(String(afterSize)) * 16) % 1 }).toEqual({
        role,
        part: 0,
      });
    }
  });

  it("finds the holder's colours stale when one channel of the committed Rust differs", () => {
    const made = outputs(sourceOf(read, list), fontFolders(root));
    // What `tokens.ts --check` compares: the committed file at each path `make tokens` writes.
    const committed = (files: Record<string, string>) =>
      Object.fromEntries(Object.keys(made).map((path) => [path, reading(files)(path)]));
    expect(drift(made, committed({}))).toEqual([]);
    const rust = read(RUST_OUT);
    const edited = rust.replace(/0x[0-9a-f]{2}/, "0xzz");
    expect(edited).not.toBe(rust);
    expect(drift(made, committed({ [RUST_OUT]: edited }))).toEqual([RUST_OUT]);
  });

  it("has every hex filled already, so make tokens rewrites nothing", () => {
    expect(hexFills(sourceOf(read, list), read)).toEqual({});
  });

  it("is filled once by make tokens when a hex is wrong, and left alone the second time", () => {
    const file = "primitives.tokens.json";
    const broken = read(dir + file).replace(/"hex": "#(?!000001")[0-9a-f]{6}"/, '"hex": "#000001"');
    expect(broken).not.toBe(read(dir + file));
    const first = hexFills(
      sourceOf(reading({ [dir + file]: broken }), list),
      reading({ [dir + file]: broken }),
    );
    expect(Object.keys(first)).toEqual([dir + file]);
    expect(first[dir + file]).toBe(read(dir + file));
    const again = reading(first);
    expect(hexFills(sourceOf(again, list), again)).toEqual({});
  });

  it("refuses a token file in design/tokens/ that the resolver doesn't name", () => {
    expect(tokenFiles(root)).toContain("modes/dark.tokens.json");
    const stray = "modes/stray.tokens.json";
    const source = sourceOf(reading({ [dir + stray]: "{}" }), () => [...tokenFiles(root), stray]);
    expect(() => load(source)).toThrow(`${stray}: the resolver doesn't name it`);
  });
});

const GEIST = "design/fonts/geist";
const folders = fontFolders(root);
const geist = folders.find((f) => f.dir === GEIST);
function geistFolder(): FontFolder {
  if (geist === undefined) throw new Error(`no ${GEIST}`);
  return geist;
}
/** A committed file of Geist's, by name. */
function geistFile(name: string): Uint8Array {
  const bytes = geist?.files.get(name);
  if (bytes === undefined) throw new Error(`no ${GEIST}/${name}`);
  return bytes;
}
/** The committed font folders with `change` over Geist's files: one set to undefined is removed. */
function withGeist(change: Record<string, Uint8Array | undefined>): FontFolder[] {
  return folders.map((f) => {
    if (f !== geist) return f;
    const files = new Map(f.files);
    for (const [name, bytes] of Object.entries(change)) {
      if (bytes === undefined) files.delete(name);
      else files.set(name, bytes);
    }
    return { ...f, files };
  });
}
/** `bytes` with the low bit of the byte at 100 flipped. */
const flipped = (bytes: Uint8Array) => Uint8Array.from(bytes, (b, i) => (i === 100 ? b ^ 1 : b));

describe("the committed fonts", () => {
  const source = sourceOf(read, list);

  it("fail the tokens check when a face's byte changes, and pass as committed", () => {
    expect(() => outputs(source, folders)).not.toThrow();
    expect(() =>
      outputs(
        source,
        withGeist({ "Geist-Variable.woff2": flipped(geistFile("Geist-Variable.woff2")) }),
      ),
    ).toThrow(`${GEIST}/Geist-Variable.woff2: sha256 `);
  });

  it("fail it without the licence, or with a font file the pin doesn't record", () => {
    expect(() => outputs(source, withGeist({ "OFL.txt": undefined }))).toThrow(
      `${GEIST}/OFL.txt: missing`,
    );
    expect(() =>
      outputs(source, withGeist({ "Geist-Thin.woff2": geistFile("Geist-Variable.woff2") })),
    ).toThrow(`${GEIST}/Geist-Thin.woff2: font.json doesn't record it`);
  });

  it("pin one variable face that draws every weight of the type scale", () => {
    const faces = pinOf(geistFolder()).faces;
    for (const weight of [400, 650, 750]) {
      expect(faces.filter((f) => covers(f.weight, weight))).toHaveLength(1);
    }
  });
});

/** A colour token's hex in the light scheme, by path. */
function hexOf(path: string): string {
  const { permutations } = load(sourceOf(read, list));
  const token = permutations[0]?.tokens.get(path);
  if (token?.resolved.type !== "color") throw new Error(`${path} is not a colour`);
  return token.resolved.value.hex ?? "";
}

describe("the app icon", () => {
  // The browser and the OS draw it as an image, where no token resolves, so it holds sRGB
  // literals: the text colour, the background and the mark's lit square in the dark.
  const expected = new Set(["color.neutral.12", "color.neutral.1", "color.red-dark.9"].map(hexOf));
  const icons = [`${WEB_PUBLIC}/icon.svg`, `${WEB_PUBLIC}/apple-touch-icon.png`];

  it.each(icons)("%s draws only the source's colours", (icon) => {
    expect(drawnIn(icon)).toEqual(expected);
  });
});
