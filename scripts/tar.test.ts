import { expect, it } from "vitest";
import { tarred } from "./tar.ts";

const AT = 1_798_426_470;
const program = { name: "bazhen-1/bazhen", mode: 0o755, data: Buffer.from("program") };
const note = { name: "bazhen-1/licences.txt", mode: 0o644, data: Buffer.alloc(512, "n") };

const field = (tar: Buffer, at: number, length: number) =>
  tar
    .subarray(at, at + length)
    .toString("latin1")
    .replace(/\0.*$/s, "");

it("holds each file with its rights, the time given and no person's name", () => {
  const tar = tarred([program, note], AT);
  const header = [
    [0, 100],
    [100, 8],
    [108, 8],
    [116, 8],
    [124, 12],
    [136, 12],
    [265, 32],
  ].map(([at = 0, length = 0]) => field(tar, at, length));
  const time = AT.toString(8).padStart(11, "0");
  expect(header).toEqual([
    "bazhen-1/bazhen",
    "0000755",
    "0000000",
    "0000000",
    "00000000007",
    time,
    "",
  ]);
  expect(tar.subarray(512, 519).toString()).toBe("program");
  expect(field(tar, 1024, 100)).toBe("bazhen-1/licences.txt");
  // A header and a block for each, then two empty blocks.
  expect(tar.length).toBe(6 * 512);
});

it("refuses a name or a file its header has no room for", () => {
  expect(() => tarred([{ ...note, name: "n".repeat(101) }], AT)).toThrow("too long");
  expect(() => tarred([{ ...note, name: "ñ" }], AT)).toThrow("ASCII");
});
