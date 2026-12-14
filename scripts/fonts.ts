// `make fonts`: writes each bundled font's files in design/fonts/<font>/ from the release its
// font.json pins, unchanged, and records each file's sha256 there. With `--verify`, writes
// nothing and fails when the release's asset isn't the pinned one or a committed file differs
// from the release's. Both need the network, so `make check` runs neither: it holds the files to
// the recorded hashes, and CI's fonts workflow runs `--verify` when they change.

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { inflateRawSync } from "node:zlib";
import { isMain } from "./is-main.ts";
import { assetUrl, type FontPin, PIN_FILE } from "./token-source.ts";
import { fontFolders, pinOf } from "./tokens.ts";
import { sha256 } from "./woff2.ts";

const root = fileURLToPath(new URL("../", import.meta.url));

const END_OF_CENTRAL_DIRECTORY = 0x06054b50;
const CENTRAL_ENTRY = 0x02014b50;
const LOCAL_HEADER = 0x04034b50;

/** The files of a zip archive, by path: stored or deflated, as GitHub's release zips are. */
export function zipFiles(zip: Uint8Array): Map<string, Buffer> {
  const bytes = Buffer.from(zip.buffer, zip.byteOffset, zip.byteLength);
  let end = bytes.length - 22;
  while (end >= 0 && bytes.readUInt32LE(end) !== END_OF_CENTRAL_DIRECTORY) end--;
  if (end < 0) throw new Error("not a zip archive: no end of central directory");
  const entries = bytes.readUInt16LE(end + 10);
  let at = bytes.readUInt32LE(end + 16);
  const files = new Map<string, Buffer>();
  for (let e = 0; e < entries; e++) {
    if (bytes.readUInt32LE(at) !== CENTRAL_ENTRY) throw new Error("a central entry it can't read");
    const method = bytes.readUInt16LE(at + 10);
    const compressed = bytes.readUInt32LE(at + 20);
    const size = bytes.readUInt32LE(at + 24);
    const nameLength = bytes.readUInt16LE(at + 28);
    const extraLength = bytes.readUInt16LE(at + 30);
    const commentLength = bytes.readUInt16LE(at + 32);
    const local = bytes.readUInt32LE(at + 42);
    const name = bytes.toString("utf8", at + 46, at + 46 + nameLength);
    at += 46 + nameLength + extraLength + commentLength;
    if (name.endsWith("/")) continue;
    if (bytes.readUInt32LE(local) !== LOCAL_HEADER) throw new Error(`${name}: no local header`);
    const data = local + 30 + bytes.readUInt16LE(local + 26) + bytes.readUInt16LE(local + 28);
    const stored = bytes.subarray(data, data + compressed);
    const body =
      method === 0
        ? Buffer.from(stored)
        : method === 8
          ? inflateRawSync(stored, { maxOutputLength: Math.max(size, 1) })
          : undefined;
    if (body === undefined) throw new Error(`${name}: compression method ${method}`);
    if (body.length !== size) throw new Error(`${name}: ${body.length} bytes, not ${size}`);
    files.set(name, body);
  }
  return files;
}

/** Each font folder under design/fonts/, with its pin. */
const pins = () => fontFolders(root).map((folder) => ({ dir: folder.dir, pin: pinOf(folder) }));

/** The pinned asset's files, or throws when the asset isn't the one the pin records. */
async function release(pin: FontPin): Promise<Map<string, Buffer>> {
  const url = assetUrl(pin);
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  const zip = new Uint8Array(await response.arrayBuffer());
  const got = sha256(zip);
  if (got !== pin.sha256) throw new Error(`${url}: sha256 ${got}, not the pinned ${pin.sha256}`);
  return zipFiles(zip);
}

/** The release's bytes of each file the pin records, or why one is missing. */
function upstreamOf(pin: FontPin, files: Map<string, Buffer>) {
  return [pin.licence, ...pin.faces].map((f) => {
    const bytes = files.get(f.from);
    if (bytes === undefined) throw new Error(`${pin.asset} has no ${f.from}`);
    return { ...f, bytes };
  });
}

/** The pin with each file's sha256 as `bytes` hash. */
export function rehashed(pin: FontPin, bytes: ReadonlyMap<string, Uint8Array>): FontPin {
  const hash = <F extends { file: string; sha256: string }>(f: F): F => {
    const b = bytes.get(f.file);
    return b === undefined ? f : { ...f, sha256: sha256(b) };
  };
  return { ...pin, licence: hash(pin.licence), faces: pin.faces.map(hash) };
}

async function write(): Promise<void> {
  for (const { dir, pin } of pins()) {
    const files = upstreamOf(pin, await release(pin));
    for (const f of files) writeFileSync(join(root, dir, f.file), f.bytes);
    const next = rehashed(pin, new Map(files.map((f) => [f.file, f.bytes])));
    writeFileSync(join(root, dir, PIN_FILE), `${JSON.stringify(next, null, 2)}\n`);
    for (const f of files) console.log(`fonts: ${dir}/${f.file} ${f.bytes.length} bytes`);
  }
}

async function verify(): Promise<string[]> {
  const problems: string[] = [];
  for (const { dir, pin } of pins()) {
    for (const f of upstreamOf(pin, await release(pin))) {
      const path = `${dir}/${f.file}`;
      if (!f.bytes.equals(readFileSync(join(root, path)))) {
        problems.push(`${path} differs from ${pin.release}'s ${f.from}.`);
      }
      if (sha256(f.bytes) !== f.sha256)
        problems.push(`${path}: ${PIN_FILE}'s sha256 isn't upstream's.`);
    }
  }
  return problems;
}

if (isMain(import.meta)) {
  try {
    if (process.argv.includes("--verify")) {
      const problems = await verify();
      for (const problem of problems) console.error(problem);
      if (problems.length > 0) process.exit(1);
    } else {
      await write();
    }
  } catch (e) {
    console.error(e instanceof Error ? e.message : String(e));
    process.exit(1);
  }
}
