import { expect, it } from "vitest";
import { copiesFromPress } from "./pending-copy.ts";

it("starts a copy at the press in Safari alone, by what each browser says made it", () => {
  const safari = "Apple Computer, Inc.";
  const chrome = "Google Inc.";
  const firefox = "";
  expect([safari, chrome, firefox].map(copiesFromPress)).toEqual([true, false, false]);
});
