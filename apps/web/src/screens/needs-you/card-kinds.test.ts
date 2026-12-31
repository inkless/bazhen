// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { kindOf, titleOf } from "./card-kinds.tsx";
import { needRow } from "./needs.fixture.ts";

describe("kindOf", () => {
  it("gives a kind this build doesn't know nothing of its own, whatever it is called", () => {
    const kinds = ["a_kind_from_later", "constructor", "__proto__"];
    expect(kinds.map((kind) => kindOf(needRow("a", { kind })))).toEqual([{}, {}, {}]);
  });
});

describe("titleOf", () => {
  it("names what an agent asks by its first line, and anything else by all of it", () => {
    const summary = "Which one?\nBoth work.";
    const titles = ["question", "failed"].map((kind) => titleOf(needRow("a", { kind, summary })));
    expect(titles).toEqual(["Which one?", summary]);
  });
});
