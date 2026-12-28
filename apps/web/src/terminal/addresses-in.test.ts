import { describe, expect, it } from "vitest";
import { addressesIn } from "./addresses-in.ts";

const A = "https://a.example/x";
const found = (text: string) => addressesIn(text).map(({ address }) => address);

describe("the addresses in a text", () => {
  it.each([
    ["ends a sentence", `Read ${A}. Then ${A}! Or ${A}?`, [A, A, A]],
    ["comes before a comma or a colon", `${A}, ${A}; ${A}:`, [A, A, A]],
    ["is in brackets or quotes", `(${A}) [${A}] <${A}> "${A}" '${A}' “${A}”`, [A, A, A, A, A, A]],
    ["has brackets of its own", `(see ${A}_(b)).`, [`${A}_(b)`]],
    ["is on a line of its own", `Design:\n${A}\nChoices`, [A]],
  ])("end where the address does where one %s", (_, text, addresses) => {
    expect(found(text)).toEqual(addresses);
  });

  it("are said with where each starts", () => {
    expect(addressesIn(`a ${A}, ${A}/y`)).toEqual([
      { address: A, at: 2 },
      { address: `${A}/y`, at: 4 + A.length },
    ]);
  });

  it("are none in a text with only names, paths and other schemes", () => {
    const text =
      "design.html /tasks/LK-1 www.a.example javascript:alert(1) file:///etc a@a.example";
    expect(found(text)).toEqual([]);
  });

  it("are whole however long", () => {
    const long = `${A}/${"0123456789".repeat(500)}`;
    expect(found(`see ${long}.`)).toEqual([long]);
  });
});
