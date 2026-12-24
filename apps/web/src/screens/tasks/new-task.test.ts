import { describe, expect, it } from "vitest";
import { taskOf } from "./new-task.ts";

describe("taskOf", () => {
  it("takes the first line as the title and the rest as the brief", () => {
    expect(taskOf("\n Write a haiku \n\nThree lines,\nabout rain.\n")).toEqual({
      title: "Write a haiku",
      brief: "Three lines,\nabout rain.",
    });
  });

  it("gives all of it as the brief where there is one line only", () => {
    expect(taskOf(" Write a haiku ")).toEqual({ title: "Write a haiku", brief: "Write a haiku" });
  });

  it("gives all of it as the brief where the first line is too long for a title, cut there", () => {
    const words = `${"é".repeat(201)}\nThen this.`;
    expect(taskOf(words)).toEqual({ title: `${"é".repeat(199)}…`, brief: words });
  });

  it("keeps a first line of just the longest title whole, by characters and not by their size", () => {
    const line = "😀".repeat(200);
    expect(taskOf(`${line}\nThen this.`)).toEqual({ title: line, brief: "Then this." });
  });

  it("puts a space for a tab in the title, which may hold none", () => {
    expect(taskOf("Fix\tthe  build\nNow.").title).toBe("Fix the build");
  });
});
