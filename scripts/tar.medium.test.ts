// The archive as the system's own tar reads it, GNU's on Linux and BSD's on a Mac.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, expect, it } from "vitest";
import { tarred } from "./tar.ts";

const scratch = mkdtempSync(join(tmpdir(), "bz-tar-"));
afterAll(() => rmSync(scratch, { recursive: true, force: true }));

it("is unpacked by the system's tar, byte for byte, with its rights and times", () => {
  const data = Buffer.from(Array.from({ length: 1500 }, (_, i) => i % 256));
  const files = [
    { name: "a/program", mode: 0o755, data },
    { name: "a/note", mode: 0o644, data: Buffer.alloc(0) },
  ];
  writeFileSync(join(scratch, "a.tar"), tarred(files, 1_798_426_470));
  execFileSync("tar", ["-xf", join(scratch, "a.tar"), "-C", scratch]);
  const program = join(scratch, "a/program");
  expect(readFileSync(program).equals(data)).toBe(true);
  expect(statSync(program).mode & 0o111).toBe(0o111);
  expect(statSync(program).mtimeMs).toBe(1_798_426_470_000);
  expect(statSync(join(scratch, "a/note")).mode & 0o111).toBe(0);
});
