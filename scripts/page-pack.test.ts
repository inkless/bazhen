import { expect, it } from "vitest";
import { packed, unpacked } from "./page-pack.ts";

const page = new Map(
  Object.entries({ "index.html": "<p>page</p>", "assets/a.js": "a()", "build-id": "0f\n" }).map(
    ([name, text]) => [name, Buffer.from(text)] as const,
  ),
);

it("a packed page holds each file as it was", async () => {
  expect(unpacked(await packed(page))).toEqual(page);
});

it("a packed page isn't read when it lists less than it holds, more, or a file twice", async () => {
  const pack = await packed(page);
  const twice = Buffer.from(pack.toString("latin1").replace("assets/a.js", "index.html"), "latin1");
  expect(() => unpacked(Buffer.concat([pack, Buffer.of(0)]))).toThrow("its files end at");
  expect(() => unpacked(pack.subarray(0, -1))).toThrow("unexpected end of file");
  expect(() => unpacked(twice)).toThrow("it lists index.html twice");
  expect(() => unpacked(Buffer.of())).toThrow("it isn't a packed web build");
});
