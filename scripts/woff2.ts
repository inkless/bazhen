// Reads the few tables of a WOFF2 font the font scripts and the token generator need, with Node's
// brotli, so neither needs fontTools.

import { createHash } from "node:crypto";
import { brotliDecompressSync } from "node:zlib";

export const sha256 = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex");

/** WOFF2's known-table index (its spec's table 5.1) of the tables read here, or transformed. */
const TABLE = { cmap: 0, head: 1, hhea: 2, hmtx: 3, maxp: 4, glyf: 10, loca: 11 } as const;
const ARBITRARY_TAG = 63;

export interface Woff2 {
  readonly unitsPerEm: number;
  /** `hhea`'s, in font units: the descender is negative, as the font stores it. */
  readonly ascender: number;
  readonly descender: number;
  readonly lineGap: number;
  /** Each glyph's advance, by glyph id. */
  readonly advances: readonly number[];
  /** The glyph the font's BMP cmap maps `codePoint` to, or undefined for none. */
  glyphOf(codePoint: number): number | undefined;
}

/** The tables of a WOFF2 file, decompressed, by known-table index. */
function tablesOf(woff2: Uint8Array) {
  const file = new DataView(woff2.buffer, woff2.byteOffset, woff2.byteLength);
  if (file.getUint32(0) !== 0x774f4632) throw new Error("not a WOFF2 file");
  const numTables = file.getUint16(12);
  const compressedSize = file.getUint32(20);
  let at = 48;
  const base128 = () => {
    let value = 0;
    for (let i = 0; i < 5; i++) {
      const byte = file.getUint8(at++);
      value = value * 128 + (byte & 0x7f);
      if ((byte & 0x80) === 0) return value;
    }
    throw new Error("UIntBase128 longer than 5 bytes");
  };
  const tables = new Map<number, { offset: number; transformed: boolean }>();
  let offset = 0;
  for (let t = 0; t < numTables; t++) {
    const flags = file.getUint8(at++);
    const index = flags & 0x3f;
    const version = flags >> 6;
    if (index === ARBITRARY_TAG) at += 4;
    const length = base128();
    const nullTransform =
      index === TABLE.glyf || index === TABLE.loca ? version === 3 : version === 0;
    const stored = nullTransform ? length : base128();
    tables.set(index, { offset, transformed: !nullTransform });
    offset += stored;
  }
  // The stream holds the tables back to back, so it decompresses to their lengths' sum.
  const data = brotliDecompressSync(woff2.subarray(at, at + compressedSize), {
    maxOutputLength: Math.max(offset, 1),
  });
  if (data.length !== offset) throw new Error(`tables of ${data.length} bytes, not ${offset}`);
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  const table = (index: number) => {
    const found = tables.get(index);
    if (found === undefined) throw new Error(`no table ${index}`);
    return found;
  };
  return { view, table };
}

/** A cmap subtable of Basic Multilingual Plane code points: Unicode's own, or Windows'. */
const unicodeBmp = (platform: number, encoding: number) =>
  platform === 0 || (platform === 3 && encoding === 1);

/** The glyph a font's format 4 cmap subtable, the BMP's, maps a code point to. */
function cmapLookup(view: DataView, cmap: number): (codePoint: number) => number | undefined {
  const count = view.getUint16(cmap + 2);
  const bmp = Array.from({ length: count }, (_, i) => ({
    platform: view.getUint16(cmap + 4 + i * 8),
    encoding: view.getUint16(cmap + 6 + i * 8),
    at: cmap + view.getUint32(cmap + 8 + i * 8),
  })).find((s) => unicodeBmp(s.platform, s.encoding) && view.getUint16(s.at) === 4)?.at;
  if (bmp === undefined) throw new Error("no Unicode cmap of format 4");
  const segments = view.getUint16(bmp + 6) / 2;
  const ends = bmp + 14;
  const starts = ends + segments * 2 + 2;
  const deltas = starts + segments * 2;
  const rangeOffsets = deltas + segments * 2;
  return (cp) => {
    for (let s = 0; s < segments; s++) {
      if (cp > view.getUint16(ends + s * 2)) continue;
      const start = view.getUint16(starts + s * 2);
      if (cp < start) return undefined;
      const delta = view.getInt16(deltas + s * 2);
      const rangeAt = rangeOffsets + s * 2;
      const rangeOffset = view.getUint16(rangeAt);
      if (rangeOffset === 0) return (cp + delta) & 0xffff;
      const glyph = view.getUint16(rangeAt + rangeOffset + (cp - start) * 2);
      return glyph === 0 ? undefined : (glyph + delta) & 0xffff;
    }
    return undefined;
  };
}

/** A WOFF2 font's em, `hhea` vertical metrics, advances and Unicode cmap. */
export function readWoff2(woff2: Uint8Array): Woff2 {
  const { view, table } = tablesOf(woff2);
  const hhea = table(TABLE.hhea).offset;
  const numberOfHMetrics = view.getUint16(hhea + 34);
  if (numberOfHMetrics === 0) throw new Error("an hhea with no horizontal metrics");
  const numGlyphs = view.getUint16(table(TABLE.maxp).offset + 4);
  // A transformed hmtx drops the side bearings glyf can give. fontTools writes one only when its
  // `woff2 compress` is asked to (`--hmtx-transform`), never from `subset`, so one is refused
  // rather than read by code nothing exercises.
  const hmtx = table(TABLE.hmtx);
  if (hmtx.transformed) throw new Error("a transformed hmtx, which subset never writes");
  const advances = Array.from({ length: numGlyphs }, (_, glyph) =>
    view.getUint16(hmtx.offset + Math.min(glyph, numberOfHMetrics - 1) * 4),
  );
  const glyphOf = cmapLookup(view, table(TABLE.cmap).offset);
  return {
    unitsPerEm: view.getUint16(table(TABLE.head).offset + 18),
    ascender: view.getInt16(hhea + 4),
    descender: view.getInt16(hhea + 6),
    lineGap: view.getInt16(hhea + 8),
    advances,
    glyphOf,
  };
}
