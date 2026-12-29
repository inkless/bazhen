import { describe, expect, it } from "vitest";
import { z } from "zod";
import {
  denialReason,
  linkedShellTakesNoCwd,
  nameInACommand,
  noControl,
  ownComputerName,
  permissionModeFitsHarness,
  reasonOnDenial,
  refusingOwnProto,
  screenText,
  unmarkedPasteIsAscii,
  utf8AtMost1024Bytes,
  utf8AtMost32Bytes,
  utf8AtMost64Bytes,
  wellFormed,
} from "./checks.ts";

describe("the checks the Rust schema names", () => {
  it.each([
    [utf8AtMost32Bytes, 32],
    [utf8AtMost64Bytes, 64],
    [utf8AtMost1024Bytes, 1024],
  ])("counts UTF-8 bytes, not characters, up to the budget", (check, max) => {
    expect(check("a".repeat(max))).toBe(true);
    expect(check("a".repeat(max + 1))).toBe(false);
    expect(check("é".repeat(max / 2))).toBe(true);
    expect(check(`${"é".repeat(max / 2)}a`)).toBe(false);
    expect(check.message).toBe(`at most ${max} UTF-8 bytes`);
  });

  it("refuses a lone surrogate, which has no UTF-8, and takes a pair", () => {
    expect(wellFormed("\ud83d")).toBe(false);
    expect(wellFormed("a\ude00")).toBe(false);
    expect(wellFormed("\ud83d\ude00")).toBe(true);
  });

  it.each(["\n", "\t", "\u0000", "\u001b", "\u007f", "\u0080", "\u009f"])(
    "refuses the control %j, and a screen takes it only as a newline",
    (control) => {
      expect(noControl(`a${control}`)).toBe(false);
      expect(screenText(`a${control}`)).toBe(control === "\n");
    },
  );

  it("takes each permission mode only for a harness that has it", () => {
    const modes = ["ask", "acceptEdits", "plan", "auto", "readOnly"];
    const taken = (harness: string) =>
      modes.filter((permissionMode) => permissionModeFitsHarness({ harness, permissionMode }));
    expect(["claude-code", "codex", "opencode"].map(taken)).toEqual([
      ["ask", "acceptEdits", "plan", "auto"],
      ["ask", "auto", "readOnly"],
      ["ask", "acceptEdits", "plan"],
    ]);
    expect(permissionModeFitsHarness({ harness: "opencode" })).toBe(true);
  });

  it("takes text past ASCII that holds no control", () => {
    expect(noControl("a\u00a0é")).toBe(true);
    expect(screenText("a\u00a0é\n")).toBe(true);
  });

  it("takes text beyond printable ASCII in a paste only marked with brackets", () => {
    expect(unmarkedPasteIsAscii({ text: " ~", brackets: false })).toBe(true);
    expect(unmarkedPasteIsAscii({ text: "é", brackets: false })).toBe(false);
    expect(unmarkedPasteIsAscii({ text: "é", brackets: true })).toBe(true);
  });

  it("refuses an own __proto__ key a record would skip, and nothing else", () => {
    const record = z.preprocess(refusingOwnProto, z.record(z.string(), z.string()));
    expect(
      z.record(z.string(), z.string()).safeParse(JSON.parse('{"__proto__":"x"}')).success,
    ).toBe(true);
    expect(record.safeParse(JSON.parse('{"__proto__":"x"}')).success).toBe(false);
    expect(record.safeParse({ a: "x", constructor: "y" }).success).toBe(true);
  });

  it("takes a reason only with a denial, and none that is blank or holds an escape", () => {
    expect(reasonOnDenial({ decision: "deny", reason: "Not on main." })).toBe(true);
    expect(reasonOnDenial({ decision: "allow" })).toBe(true);
    expect(reasonOnDenial({ decision: "allow", reason: "Go on." })).toBe(false);
    expect(denialReason("Not on main.\nUse a branch.")).toBe(true);
    expect(denialReason(" \n\t")).toBe(false);
    expect(denialReason("\u001b[1mbold")).toBe(false);
  });

  it("takes a computer's name only where a command can hold something of it", () => {
    expect(["Work Mac", "办公室 2", "7"].map((name) => nameInACommand(name))).toEqual([
      true,
      true,
      true,
    ]);
    expect(["办公室", "--", "_", "Mac\ud83d"].map((name) => nameInACommand(name))).toEqual([
      false,
      false,
      false,
      false,
    ]);
  });

  it("takes a name of this computer in any script, but none that hides something", () => {
    const names = ["Living Room", "办公室", "a\nb", "a\u202eb", "a\u200bb"];
    expect(names.map((name) => ownComputerName(name))).toEqual([true, true, false, false, false]);
  });

  it("takes a cwd only for a shell linked to no agent", () => {
    expect(linkedShellTakesNoCwd({})).toBe(true);
    expect(linkedShellTakesNoCwd({ cwd: "/tmp" })).toBe(true);
    expect(linkedShellTakesNoCwd({ linkedAgentId: "agent_x" })).toBe(true);
    expect(linkedShellTakesNoCwd({ linkedAgentId: "agent_x", cwd: "/tmp" })).toBe(false);
  });
});
