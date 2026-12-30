import { describe, expect, it } from "vitest";
import { docsOf } from "./docs.ts";

const at = (tag: string) => `https://github.com/inkless/bazhen/blob/${tag}/docs`;

describe("where the docs are", () => {
  it("is at the tag of a release, and on main for a build between two and for one not known", () => {
    expect(["0.1.0", "0.2.0-beta.1", "0.1.0-dev", undefined].map(docsOf)).toEqual([
      at("v0.1.0"),
      at("v0.2.0-beta.1"),
      at("main"),
      at("main"),
    ]);
  });
});
