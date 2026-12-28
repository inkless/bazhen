import { describe, expect, it } from "vitest";
import { looksOf } from "./names.ts";

describe("two computers' names", () => {
  it("look alike where a person could take one for the other", () => {
    const like = [
      "pc",
      " P C ",
      "P\u034fC",
      "P\u00adC",
      "РС",
      "ΡC",
      "ＰＣ",
      "P\u0327C",
      "PC\ufe0f",
    ];
    expect(like.filter((name) => looksOf(name) !== looksOf("PC"))).toEqual([]);
    expect(looksOf("MaiI-01")).toBe(looksOf("mail-Ol"));
  });

  it("look different where they are", () => {
    const names = ["PC", "Mac", "dev box", "dev box 2", "电脑", "Дом", "🖥 desk"];
    expect(new Set(names.map(looksOf)).size).toBe(names.length);
  });
});
