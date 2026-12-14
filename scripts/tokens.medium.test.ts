import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { drift } from "./protocol-schema.ts";
import { load } from "./token-source.ts";
import { RUST_OUT } from "./tokens-rust.ts";
import { hexFills, outputs, RESOLVER, sourceOf, tokenFiles } from "./tokens.ts";

const root = fileURLToPath(new URL("../", import.meta.url));
const read = (path: string) => readFileSync(join(root, path), "utf8");
const dir = RESOLVER.slice(0, RESOLVER.lastIndexOf("/") + 1);
const list = () => tokenFiles(root);
/** Reads `files` in place of what is committed. */
const reading = (files: Record<string, string>) => (path: string) => files[path] ?? read(path);
const coloursIn = (svg: string) =>
  new Set(svg.match(/#[0-9a-f]{6}\b/gi)?.map((h) => h.toLowerCase()));

describe("the committed token source", () => {
  it("makes exactly the committed outputs", () => {
    for (const [path, text] of Object.entries(outputs(sourceOf(read, list)))) {
      expect({ path, text }).toEqual({ path, text: read(path) });
    }
  });

  it("finds the holder's colours stale when one channel of the committed Rust differs", () => {
    const made = outputs(sourceOf(read, list));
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

/** A colour token's hex in the light scheme, by path. */
function hexOf(path: string): string {
  const { permutations } = load(sourceOf(read, list));
  const token = permutations[0]?.tokens.get(path);
  if (token?.resolved.type !== "color") throw new Error(`${path} is not a colour`);
  return token.resolved.value.hex ?? "";
}

describe("the app icons", () => {
  // The browser and the OS draw them as images, where no token resolves, so they hold sRGB
  // literals: the text colour, the background and the dark accent.
  const expected = new Set(["color.neutral.12", "color.neutral.1", "color.blue-dark.9"].map(hexOf));

  it.each(["apps/web/public/icon.svg", "apps/notify-mac/icon.svg"])(
    "%s draws only the source's colours",
    (icon) => {
      expect(coloursIn(read(icon))).toEqual(expected);
    },
  );
});
