import { expect, it } from "vitest";
import { isAllowed } from "./page-licences.ts";

const LIST = ["MIT", "Apache-2.0"];

it("allows a licence on the list, or a choice that has one on it", () => {
  const named = [
    "MIT",
    "apache-2.0",
    "(MIT OR GPL-3.0)",
    "GPL-3.0 OR Apache-2.0",
    "MIT AND Apache-2.0",
  ];
  expect(named.filter((name) => !isAllowed(name, LIST))).toEqual([]);
});

it("refuses a licence that isn't on the list, and one it can't read", () => {
  const named = [
    "GPL-3.0",
    "MIT AND GPL-3.0",
    "MIT OR (GPL-3.0 AND MIT)",
    "SEE LICENSE IN x",
    "MITx",
    "",
    undefined,
    { type: "MIT" },
  ];
  expect(named.filter((name) => isAllowed(name, LIST))).toEqual([]);
});
