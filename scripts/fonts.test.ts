import { deflateRawSync } from "node:zlib";
import { describe, expect, it } from "vitest";
import { rehashed, zipFiles } from "./fonts.ts";
import { readFontPin } from "./token-source.ts";
import { sha256 } from "./woff2.ts";

/** A zip of `entries`, each stored (method 0) or deflated (8), as a zip writer lays it out. */
function zip(entries: readonly { name: string; data: Buffer; method: 0 | 8 }[]): Buffer {
  const locals: Buffer[] = [];
  const centrals: Buffer[] = [];
  let offset = 0;
  for (const { name, data, method } of entries) {
    const body = method === 8 ? deflateRawSync(data) : data;
    const nameBytes = Buffer.from(name);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(method, 8);
    local.writeUInt32LE(body.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBytes.length, 26);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(method, 10);
    central.writeUInt32LE(body.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(nameBytes.length, 28);
    central.writeUInt32LE(offset, 42);
    locals.push(local, nameBytes, body);
    centrals.push(central, nameBytes);
    offset += 30 + nameBytes.length + body.length;
  }
  const directory = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, directory, end]);
}

describe("zipFiles", () => {
  it("reads stored and deflated files by path, and skips folders", () => {
    const text = Buffer.from("Geist ".repeat(200));
    const files = zipFiles(
      zip([
        { name: "font/", data: Buffer.alloc(0), method: 0 },
        { name: "font/OFL.txt", data: Buffer.from("licence"), method: 0 },
        { name: "font/Face.woff2", data: text, method: 8 },
      ]),
    );
    expect([...files.keys()]).toEqual(["font/OFL.txt", "font/Face.woff2"]);
    expect([
      files.get("font/OFL.txt")?.toString(),
      files.get("font/Face.woff2")?.equals(text),
    ]).toEqual(["licence", true]);
  });

  it("refuses what isn't a zip", () => {
    expect(() => zipFiles(Buffer.from("not a zip at all, just some bytes"))).toThrow(
      "no end of central directory",
    );
  });
});

describe("rehashed", () => {
  it("records each file's sha256 from its bytes, and leaves one it has no bytes for", () => {
    const zero = "0".repeat(64);
    const pin = readFontPin(
      {
        family: "Face",
        generic: "sans-serif",
        repository: "owner/face",
        release: "v1.0.0",
        asset: "face.zip",
        sha256: "a".repeat(64),
        licence: { file: "OFL.txt", from: "face/OFL.txt", sha256: zero },
        faces: [
          { file: "A.woff2", from: "face/A.woff2", weight: 400, sha256: zero },
          { file: "B.woff2", from: "face/B.woff2", weight: 700, sha256: zero },
        ],
      },
      "font.json",
    );
    const a = Buffer.from("a");
    const ofl = Buffer.from("ofl");
    const next = rehashed(
      pin,
      new Map([
        ["A.woff2", a],
        ["OFL.txt", ofl],
      ]),
    );
    expect([next.licence.sha256, ...next.faces.map((f) => f.sha256)]).toEqual([
      sha256(ofl),
      sha256(a),
      zero,
    ]);
    expect(next.sha256).toBe(pin.sha256);
  });
});
