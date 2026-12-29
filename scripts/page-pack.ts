// The web build as one file: what `make web-build` writes beside its folder, what a release checks
// (scripts/page-check.ts), and what the daemon then carries in its program and reads with
// crates/bazhen-daemon/src/web/packed.rs. A line says the format, one for each file its packed size
// and its path from the build's root, an empty one ends them, and the files follow in that order,
// each gzipped.
import { gunzipSync, gzip } from "node:zlib";
import { promisify } from "node:util";

/** A build's files, by their paths from its root, each part of one after a `/`. */
export type PageFiles = ReadonlyMap<string, Uint8Array>;

/** A pack's first line: its format's version. */
const VERSION = "bazhen page 1";

const gzipped = promisify(gzip);

/** `files` as one pack, in their order. */
export async function packed(files: PageFiles): Promise<Buffer> {
  const held = await Promise.all([...files.values()].map((file) => gzipped(file, { level: 9 })));
  const entries = [...files.keys()].map((name, i) => `${held[i]?.length} ${name}`);
  return Buffer.concat([Buffer.from(`${[VERSION, ...entries].join("\n")}\n\n`), ...held]);
}

/** The files `pack` holds. It throws where they aren't all of it, or one is listed twice. */
export function unpacked(pack: Buffer): Map<string, Buffer> {
  const end = pack.indexOf("\n\n");
  const [version, ...entries] = pack.subarray(0, Math.max(end, 0)).toString("utf8").split("\n");
  if (version !== VERSION) throw new Error("it isn't a packed web build");
  const files = new Map<string, Buffer>();
  let at = end + 2;
  for (const entry of entries) {
    const [, size, name] = /^(\d+) (.+)$/.exec(entry) ?? [];
    if (size === undefined || name === undefined) throw new Error(`it lists "${entry}"`);
    if (files.has(name)) throw new Error(`it lists ${name} twice`);
    files.set(name, gunzipSync(pack.subarray(at, at + Number(size))));
    at += Number(size);
  }
  if (at !== pack.length) throw new Error(`its files end at ${at} of its ${pack.length} bytes`);
  return files;
}

/** Every whole pack in `program`, a program one was built into. */
export function packsIn(program: Buffer): Buffer[] {
  const packs: Buffer[] = [];
  const start = `${VERSION}\n`;
  for (let at = program.indexOf(start); at >= 0; at = program.indexOf(start, at + 1)) {
    const end = program.indexOf("\n\n", at);
    if (end < 0) break;
    const entries = program.toString("utf8", at + start.length, end).split("\n");
    const sizes = entries.map((entry) => Number(/^(\d+) .+$/.exec(entry)?.[1]));
    const length = end + 2 - at + sizes.reduce((sum, size) => sum + size, 0);
    // Not a number where a line isn't an entry.
    if (at + length <= program.length) packs.push(program.subarray(at, at + length));
  }
  return packs;
}
