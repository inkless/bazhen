// The WOFF2 reader against the committed variable face, as fontTools 4.68 reads the same file.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { readWoff2, type Woff2 } from "./woff2.ts";

const FACE = fileURLToPath(new URL("../design/fonts/geist/Geist-Variable.woff2", import.meta.url));
const glyphOf = (font: Woff2, char: string) => font.glyphOf(char.codePointAt(0) ?? 0);
const advanceOf = (font: Woff2, glyph: number | undefined) =>
  glyph === undefined ? undefined : font.advances[glyph];

describe("readWoff2", () => {
  const font = readWoff2(readFileSync(FACE));

  it("reads the em and hhea's line box", () => {
    expect([font.unitsPerEm, font.ascender, font.descender, font.lineGap]).toEqual([
      1000, 1005, -295, 0,
    ]);
  });

  // "a" maps through its cmap segment's glyph array, "0" and "€" through their segments' deltas.
  it("maps code points to glyphs and their advances by either path of a format 4 cmap", () => {
    const glyphs = ["a", "0", "€"].map((c) => glyphOf(font, c));
    expect(glyphs).toEqual([227, 644, 836]);
    expect(glyphs.map((g) => advanceOf(font, g))).toEqual([551, 663, 727]);
  });

  it("maps a code point the font lacks to no glyph", () => {
    expect(glyphOf(font, "一")).toBeUndefined();
  });
});
