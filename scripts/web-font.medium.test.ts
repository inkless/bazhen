// The web terminal's committed font, as `make font-terminal` (the font-terminal rail) wrote it:
// the files its README records, byte for byte, and every glyph one cell wide. It reads the woff2
// tables with Node's brotli, so it needs neither the network nor fontTools.

import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliDecompressSync } from "node:zlib";
import { describe, expect, it } from "vitest";

const FONT_DIR = fileURLToPath(new URL("../apps/web/src/terminal/font/", import.meta.url));
const CUT = [
  ...["Regular", "Bold", "Italic", "BoldItalic"].map((face) => `JetBrainsMonoNFM-${face}.woff2`),
  "JetBrainsMonoNFM-Symbols.woff2",
];
/** Every glyph's advance a cell font has, out of a 1000-unit em: a letter's, and so an icon's. */
const CELL_ADVANCE = 600;

const sha256 = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex");

/** The files the README records: each name, size and sha256. */
function recorded(text: string): { name: string; bytes: number; sha256: string }[] {
  const row = /^- `([\w.-]+\.woff2)`: (\d+) bytes, sha256 `([0-9a-f]{64})`$/gm;
  return [...text.matchAll(row)].map(([, name = "", bytes = "", hash = ""]) => ({
    name,
    bytes: Number(bytes),
    sha256: hash,
  }));
}

/** WOFF2's known-table index (its spec's table 5.1) of the tables `metrics` reads, or transforms. */
const TABLE = { head: 1, hhea: 2, hmtx: 3, maxp: 4, glyf: 10, loca: 11 } as const;
const ARBITRARY_TAG = 63;

/** A WOFF2 font's em and each glyph's advance, read from its head, hhea, maxp and hmtx tables. */
export function metrics(woff2: Uint8Array): { unitsPerEm: number; advances: number[] } {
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
  const data = brotliDecompressSync(woff2.subarray(at, at + compressedSize));
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  const table = (index: number) => {
    const found = tables.get(index);
    if (found === undefined) throw new Error(`no table ${index}`);
    return found;
  };
  const unitsPerEm = view.getUint16(table(TABLE.head).offset + 18);
  const numberOfHMetrics = view.getUint16(table(TABLE.hhea).offset + 34);
  const numGlyphs = view.getUint16(table(TABLE.maxp).offset + 4);
  // A transformed hmtx drops the side bearings glyf can give. fontTools writes one only when its
  // `woff2 compress` is asked to (`--hmtx-transform`), never from `subset`, so one is refused
  // rather than read by code nothing exercises.
  const hmtx = table(TABLE.hmtx);
  if (hmtx.transformed) throw new Error("a transformed hmtx, which subset never writes");
  const advances = Array.from({ length: numGlyphs }, (_, glyph) =>
    view.getUint16(hmtx.offset + Math.min(glyph, numberOfHMetrics - 1) * 4),
  );
  return { unitsPerEm, advances };
}

/** The advances in `woff2` that aren't one cell's. */
function offCell(woff2: Uint8Array): number[] {
  const { unitsPerEm, advances } = metrics(woff2);
  const cell = (CELL_ADVANCE * unitsPerEm) / 1000;
  return [...new Set(advances.filter((advance) => advance !== cell))];
}

describe("the committed terminal font", () => {
  const files = recorded(readFileSync(join(FONT_DIR, "README.md"), "utf8"));

  it("records each face the rail cuts, and no other font file is committed beside them", () => {
    const present = readdirSync(FONT_DIR).filter((name) => name.endsWith(".woff2"));
    expect([files.map((f) => f.name).toSorted(), present.toSorted()]).toEqual([
      CUT.toSorted(),
      CUT.toSorted(),
    ]);
  });

  it("is, byte for byte, what the rail wrote: the size and sha256 its README records", () => {
    const actual = files.map(({ name }) => {
      const bytes = readFileSync(join(FONT_DIR, name));
      return { name, bytes: bytes.length, sha256: sha256(bytes) };
    });
    expect(actual).toEqual(files);
  });

  it("draws every glyph of every face, icons included, one cell wide: 600 of a 1000-unit em", () => {
    const faces = files.map(({ name }) => readFileSync(join(FONT_DIR, name)));
    expect(faces.map((face) => [metrics(face).unitsPerEm, offCell(face)])).toEqual(
      faces.map(() => [1000, []]),
    );
    expect(
      metrics(readFileSync(join(FONT_DIR, "JetBrainsMonoNFM-Symbols.woff2"))).advances,
    ).toHaveLength(10_611);
  });
});
