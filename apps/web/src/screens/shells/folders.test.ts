import { describe, expect, it } from "vitest";
import { standaloneGroups } from "./folders.ts";
import { shellRow } from "./shells.fixture.ts";

describe("standaloneGroups", () => {
  it("keeps the view's order of folders and of the shells in each, headed by the whole path", () => {
    const shells = [
      shellRow("a", { cwd: "/z/src" }),
      shellRow("b", { cwd: "/a/src" }),
      shellRow("c", { cwd: "/z/src" }),
    ];
    const folders = [
      { id: "z", shellIds: ["c", "a"] },
      { id: "a", shellIds: ["b"] },
    ];
    expect(
      standaloneGroups(folders, shells).map((g) => [g.path, ...g.shells.map((s) => s.id)]),
    ).toEqual([
      ["/z/src", "c", "a"],
      ["/a/src", "b"],
    ]);
  });

  it("heads each folder the view sent by its own path, though two differ by a trailing slash", () => {
    const shells = [shellRow("a", { cwd: "/w/src" }), shellRow("b", { cwd: "/w/src/" })];
    const folders = [
      { id: "slash", shellIds: ["b"] },
      { id: "bare", shellIds: ["a"] },
    ];
    expect(standaloneGroups(folders, shells).map((g) => [g.id, g.path])).toEqual([
      ["slash", "/w/src/"],
      ["bare", "/w/src"],
    ]);
  });

  it("leaves out agents' shells, and a folder that holds only those", () => {
    const shells = [
      shellRow("own"),
      shellRow("linked", { linkedAgentId: "agent-1" }),
      shellRow("alone", { linkedAgentId: "agent-1", cwd: "/w" }),
    ];
    const folders = [
      { id: "both", shellIds: ["own", "linked"] },
      { id: "agents", shellIds: ["alone"] },
    ];
    expect(
      standaloneGroups(folders, shells).map((g) => [g.id, ...g.shells.map((s) => s.id)]),
    ).toEqual([["both", "own"]]);
  });
});
