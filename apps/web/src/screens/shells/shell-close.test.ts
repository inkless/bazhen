import { describe, expect, it } from "vitest";
import { type ShellClose, shellClose } from "./shell-close.ts";

const vim = { command: "vim", since: "2026-12-20T10:00:00Z" };

describe("shellClose", () => {
  it.each<[string, Parameters<typeof shellClose>, ShellClose]>([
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
    expect(shellClose(shell, standing)).toEqual(close);
  });
});
