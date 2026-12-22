import { describe, expect, it } from "vitest";
import { type TabClose, shownShell, tabClose, tabNames } from "./dock-shells.ts";

const vim = { command: "vim", since: "2026-12-20T10:00:00Z" };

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

describe("tabClose", () => {
  it.each<[string, Parameters<typeof tabClose>, TabClose]>([
    [
      "force-closes one that isn't answering",
      [{ state: "creating", foreground: null }, { offers: ["force-close"] }],
      { by: "offer", offer: "force-close" },
    ],
    [
      "dismisses a lost one, never restarting it",
      [{ state: "lost", foreground: null }, { offers: ["restart", "dismiss"] }],
      { by: "offer", offer: "dismiss" },
    ],
    [
      "closes one still starting",
      [{ state: "creating", foreground: null }, { offers: [] }],
      { by: "close", program: null },
    ],
    [
      "names the program a close would end",
      [{ state: "running", foreground: vim }, { offers: [] }],
      { by: "close", program: "vim" },
    ],
    [
      "leaves one already closing alone",
      [{ state: "closing", foreground: vim }, { offers: [] }],
      { by: "nothing" },
    ],
  ])("%s", (_, [shell, standing], close) => {
    expect(tabClose(shell, standing)).toEqual(close);
  });
});
