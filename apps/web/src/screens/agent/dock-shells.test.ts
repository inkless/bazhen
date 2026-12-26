import { describe, expect, it } from "vitest";
import { shownShell, tabNames } from "./dock-shells.ts";

describe("tabNames", () => {
  it("numbers shells of one label from the second", () => {
    const labels = ["lark", "web", "lark", "lark"];
    const names = tabNames(labels.map((label, i) => ({ id: String(i), label })));
    expect([...names.values()]).toEqual(["lark", "web", "lark (2)", "lark (3)"]);
  });
});

describe("shownShell", () => {
  it("shows the first shell once the one picked is gone", () => {
    const rows = [{ id: "a" }, { id: "b" }];
    expect([shownShell(rows, "b"), shownShell(rows, "gone"), shownShell([], "b")]).toEqual([
      { id: "b" },
      { id: "a" },
      undefined,
    ]);
  });
});
