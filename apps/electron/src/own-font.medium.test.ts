import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { FONT, fontRule } from "./own-font.ts";

let dir = "";
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bazhen-font-"));
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

const faceIn = (rule: string) =>
  Buffer.from(/base64,([^"]*)"/.exec(rule)?.[1] ?? "", "base64").toString("latin1");

describe("the font of the app's own pages", () => {
  it("is the web client's, whole, in the rule itself", () => {
    const shipped = new URL(`../../../design/fonts/geist/${FONT}`, import.meta.url);
    expect(faceIn(fontRule())).toBe(readFileSync(shipped, "latin1"));
  });

  it("comes from the first place that has it", () => {
    const [first = "", second = "", third = ""] = ["1", "2", "3"].map((name) => join(dir, name));
    writeFileSync(second, "2");
    writeFileSync(third, "3");
    expect(faceIn(fontRule([first, second, third]))).toBe("2");
  });

  it("is the system's where there is none", () => {
    expect(fontRule([join(dir, "none")])).toBe("");
  });
});
