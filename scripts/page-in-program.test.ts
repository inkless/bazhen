import { createHash } from "node:crypto";
import { expect, it } from "vitest";
import { pageInFailure } from "./page-in-program.ts";
import { packed } from "./page-pack.ts";

const page = (text: string) => packed(new Map([["index.html", Buffer.from(text)]]));
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");
const program = (...held: readonly Buffer[]) =>
  Buffer.concat([
    // The daemon's own word for the format, which begins no pack.
    Buffer.from("\u007fELF bazhen page 1 bazhen page 1\nnot a pack\n"),
    ...held.flatMap((pack) => [pack, Buffer.from("more\n\nof it")]),
  ]);

it("lets through a program with the page that was checked", async () => {
  const pack = await page("checked");
  expect(pageInFailure(program(pack), sha256(pack))).toBeUndefined();
});

it("stops at a program with another page, with none, or with one more", async () => {
  const [pack, other] = [await page("checked"), await page("changed")];
  const checked = sha256(pack);
  expect(pageInFailure(program(other), checked)).toContain(`its page is ${sha256(other)}`);
  expect(pageInFailure(program(), checked)).toContain("it holds 0 pages");
  expect(pageInFailure(program(pack, other), checked)).toContain("it holds 2 pages");
  const cutShort = Buffer.concat([program(), pack.subarray(0, -1)]);
  expect(pageInFailure(cutShort, checked)).toContain("it holds 0 pages");
});
