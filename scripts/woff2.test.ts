import { brotliCompressSync } from "node:zlib";
import { describe, expect, it } from "vitest";
import { readWoff2 } from "./woff2.ts";

/** WOFF2's known-table index of each table built here. */
const INDEX = { cmap: 0, head: 1, hhea: 2, hmtx: 3, maxp: 4 } as const;

/** A one-glyph font's tables, its hhea declaring `hMetrics` advances; the glyph is 500 wide. */
function tables(hMetrics: number): [number, Buffer][] {
  const head = Buffer.alloc(54);
  head.writeUInt16BE(1000, 18);
  const hhea = Buffer.alloc(36);
  hhea.writeInt16BE(800, 4);
  hhea.writeInt16BE(-200, 6);
  hhea.writeUInt16BE(hMetrics, 34);
  const maxp = Buffer.alloc(6);
  maxp.writeUInt16BE(1, 4);
  const hmtx = Buffer.alloc(4);
  hmtx.writeUInt16BE(500, 0);
  // One format 4 segment, the 0xFFFF end every cmap closes with.
  const cmap = Buffer.alloc(12 + 24);
  cmap.writeUInt16BE(1, 2);
  cmap.writeUInt16BE(3, 4);
  cmap.writeUInt16BE(1, 6);
  cmap.writeUInt32BE(12, 8);
  cmap.writeUInt16BE(4, 12);
  cmap.writeUInt16BE(24, 14);
  cmap.writeUInt16BE(2, 18);
  cmap.writeUInt16BE(0xffff, 26);
  cmap.writeUInt16BE(0xffff, 30);
  cmap.writeUInt16BE(1, 32);
  return [
    [INDEX.head, head],
    [INDEX.hhea, hhea],
    [INDEX.maxp, maxp],
    [INDEX.hmtx, hmtx],
    [INDEX.cmap, cmap],
  ];
}

/** A WOFF2 file of `parts`, untransformed, their stream `extra` bytes longer, or shorter. */
function woff2(parts: [number, Buffer][], extra = 0): Buffer {
  const directory = Buffer.concat(
    parts.map(([index, bytes]) =>
      Buffer.from([index, (bytes.length >> 7) | 0x80, bytes.length & 0x7f]),
    ),
  );
  const data = Buffer.concat(parts.map(([, bytes]) => bytes));
  const stream = brotliCompressSync(
    Buffer.concat([data, Buffer.alloc(Math.max(extra, 0))]).subarray(0, data.length + extra),
  );
  const header = Buffer.alloc(48);
  header.writeUInt32BE(0x774f4632, 0);
  header.writeUInt16BE(parts.length, 12);
  header.writeUInt32BE(stream.length, 20);
  return Buffer.concat([header, directory, stream]);
}

describe("readWoff2", () => {
  it("reads a font of untransformed tables", () => {
    const font = readWoff2(woff2(tables(1)));
    expect([font.unitsPerEm, font.ascender, font.descender, font.advances]).toEqual([
      1000,
      800,
      -200,
      [500],
    ]);
  });

  it("refuses an hhea with no horizontal metrics, rather than read before its hmtx", () => {
    expect(() => readWoff2(woff2(tables(0)))).toThrow("an hhea with no horizontal metrics");
  });

  it("refuses a stream that decompresses to more than its tables", () => {
    expect(() => readWoff2(woff2(tables(1), 64))).toThrow(RangeError);
  });

  it("refuses a stream that decompresses to less than its tables", () => {
    expect(() => readWoff2(woff2(tables(1), -4))).toThrow("tables of 132 bytes, not 136");
  });
});
