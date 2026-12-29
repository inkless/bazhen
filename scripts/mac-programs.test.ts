import { expect, it } from "vitest";
import { isMacProgram, systemOf, unsigned } from "./mac-programs.ts";

const numbers = (...of: number[]) => {
  const bytes = Buffer.alloc(of.length * 4);
  for (const [at, number] of of.entries()) bytes.writeUInt32LE(number, at * 4);
  return bytes;
};

/** A program for macOS 13.5 that ends in `signature`, as the linker and codesign lay one out. */
function program(signature: string, code = "code"): Buffer {
  const name = Buffer.alloc(16);
  name.write("__LINKEDIT");
  const size = signature.length;
  const end = 32 + 72 + 16 + 24 + code.length;
  const segment = Buffer.concat([
    numbers(0x19, 72),
    name,
    numbers(0, 0, 0x4000 + size, 0, 144, 0, code.length + size, 0, 1, 1, 0, 0),
  ]);
  return Buffer.concat([
    numbers(0xfeedfacf, 0x0100000c, 0, 2, 3, 112, 0, 0),
    segment,
    numbers(0x1d, 16, end, size),
    numbers(0x32, 24, 1, (13 << 16) | (5 << 8), 0, 0),
    Buffer.from(code),
    Buffer.from(signature),
  ]);
}

it("is the same program whoever signed it, and another with other code", () => {
  const electrons = unsigned(program("Electron's own"));
  expect(unsigned(program("signed by no one"))).toEqual(electrons);
  expect(unsigned(program("Electron's own", "edoc"))).not.toEqual(electrons);
});

it("reads the first system a program runs on", () => {
  expect(systemOf(program("any"))).toEqual([13, 5]);
});

it("tells a program from another file", () => {
  expect(isMacProgram(program("any"))).toBe(true);
  expect(isMacProgram(Buffer.from("#!/bin/sh\necho a script that is long enough\n"))).toBe(false);
  expect(isMacProgram(Buffer.from("short"))).toBe(false);
});
