import { expect, it } from "vitest";
import { needsFailures } from "./program-needs.ts";

/** What `readelf --wide --version-info --dynamic` says of a program with these needs. */
const read = (versions: readonly string[], libraries: readonly string[]) =>
  [
    "Dynamic section at offset 0x4c1f58 contains 2 entries:",
    ...libraries.map((name) => ` 0x0000000000000001 (NEEDED)   Shared library: [${name}]`),
    "Version symbols section '.gnu.version' contains 1 entry:",
    "  000:   0 (*local*)       2 (GLIBC_2.99)",
    "Version needs section '.gnu.version_r' contains 1 entry:",
    " Addr: 0x0000000000001c38  Offset: 0x00001c38  Link: 5 (.dynstr)",
    "  000000: Version: 1  File: libc.so.6  Cnt: 1",
    ...versions.map((name, i) => `  0x00${i}0:   Name: ${name}  Flags: none  Version: ${i + 2}`),
  ].join("\n");

const LIBC = ["libc.so.6"];

it("lets through a program that asks for the oldest glibc or an older one, and libgcc", () => {
  const versions = ["GLIBC_2.34", "GLIBC_2.2.5", "GLIBC_2.9", "GCC_4.2.0"];
  const x86 = [...LIBC, "libm.so.6", "libgcc_s.so.1", "ld-linux-x86-64.so.2"];
  expect(needsFailures("a", read(versions, x86))).toEqual([]);
  expect(needsFailures("a", read(versions, [...LIBC, "ld-linux-aarch64.so.1"]))).toEqual([]);
});

it.each(["GLIBC_2.35", "GLIBC_3.0", "GLIBC_2.34.1", "GLIBC_ABI_DT_RELR", "GLIBC_PRIVATE"])(
  "stops at a program that asks for %s",
  (version) => {
    const failures = needsFailures("a", read(["GLIBC_2.17", version], LIBC));
    expect(failures).toEqual([expect.stringMatching(`^a asks for ${version}, `)]);
  },
);

it("stops at a program that asks for a library a bare system may lack", () => {
  const failures = needsFailures("a", read(["GLIBC_2.17"], [...LIBC, "libssl.so.3"]));
  expect(failures).toEqual([expect.stringMatching(/^a asks for the library libssl\.so\.3, /)]);
});

it("stops where it reads no needs at all, as of a program it can't judge", () => {
  expect(needsFailures("a", "")).toEqual([expect.stringMatching(/^a names no version of glibc/)]);
});
