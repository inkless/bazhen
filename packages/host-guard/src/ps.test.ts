import { describe, expect, it } from "vitest";
import { parseLstart, parsePsLine, psFailure } from "./ps.ts";

describe("what ps prints, read back", () => {
  const socket = "/var/folders/x/T/bazhen/tmux.sock";
  const at = "Fri Nov 13 07:20:00 2026";

  it("reads ps's lstart in the C locale and UTC as epoch seconds", () => {
    expect(parseLstart("Thu Nov 12 17:10:38 2026")).toBe(Date.UTC(2026, 10, 12, 17, 10, 38) / 1000);
    expect(parseLstart("Mon Nov  2 01:02:03 2026")).toBe(Date.UTC(2026, 10, 2, 1, 2, 3) / 1000);
    expect(parseLstart("jeu. 12 nov. 17:10:38 2026")).toBeUndefined();
  });

  it("splits a ps line into its start and a column that holds spaces", () => {
    const start = Date.UTC(2026, 10, 13, 7, 20, 0) / 1000;
    expect([
      parsePsLine(`${at} tmux: server\n`),
      parsePsLine(`Fri Nov 13 07:20:00 2026     tmux -u -S ${socket} new-session`),
    ]).toEqual([
      { start, rest: "tmux: server" },
      { start, rest: `tmux -u -S ${socket} new-session` },
    ]);
  });

  it("reads a line it can't parse as nothing", () => {
    for (const line of ["", "tmux", "jeu. 13 nov. 07:20:00 2026 tmux", at])
      expect(parsePsLine(line)).toBeUndefined();
  });

  it("calls a pid absent only when ps exits 1 having printed nothing", () => {
    expect([
      psFailure({ code: 1, stdout: "", stderr: "" }),
      psFailure({ code: 1, stdout: "", stderr: "ps: illegal option -- w\nusage: ps" }),
      psFailure({ code: 2, stdout: "", stderr: "" }),
      psFailure({ code: "ETIMEDOUT", killed: true }),
      psFailure(new Error("spawn ps ENOENT")),
    ]).toEqual(["absent", "unreadable", "unreadable", "unreadable", "unreadable"]);
  });
});
