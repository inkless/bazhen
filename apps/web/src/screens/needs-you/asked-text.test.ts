import { describe, expect, it } from "vitest";
import { answerOf, askedOf } from "./asked-text.ts";

describe("what an agent asks, as a card draws it", () => {
  it("has its first line as the title, and paragraphs and lists below it", () => {
    const asked = askedOf(
      "Ship it on Monday?\n\nIt is ready.\nNothing waits for it.\n\n- one\n- two\n  goes on\n\n3. three\n4) four\nLast.",
    );
    expect(asked).toEqual({
      title: "Ship it on Monday?",
      blocks: [
        { kind: "text", text: "It is ready.\nNothing waits for it." },
        { kind: "bullets", items: ["one", "two\ngoes on"] },
        { kind: "numbers", from: 3, items: ["three", "four"] },
        { kind: "text", text: "Last." },
      ],
    });
  });

  it("is a title alone where it is one short line", () => {
    expect(askedOf("Pin 24 or 26?")).toEqual({ title: "Pin 24 or 26?", blocks: [] });
    expect(askedOf("x".repeat(120)).title).toBe("x".repeat(120));
  });

  it("has no title where its first line is long, as those asked before had one line for all", () => {
    const long = `${"x".repeat(119)}. Yes?`;
    expect(askedOf(long)).toEqual({ title: null, blocks: [{ kind: "text", text: long }] });
  });

  it("has no title where it is only a list, and its first words as one after empty lines", () => {
    expect(askedOf("- one\n- two")).toEqual({
      title: null,
      blocks: [{ kind: "bullets", items: ["one", "two"] }],
    });
    expect(askedOf("\n\n Go?\n1. one")).toEqual({
      title: "Go?",
      blocks: [{ kind: "numbers", from: 1, items: ["one"] }],
    });
    expect(askedOf(" \n")).toEqual({ title: "", blocks: [] });
  });

  it("takes for a list only lines that start as one's do", () => {
    const text = "Why?\n-5 degrees\n*bold*\n2.5 GB\n1.Go";
    expect(askedOf(text).blocks).toEqual([
      { kind: "text", text: "-5 degrees\n*bold*\n2.5 GB\n1.Go" },
    ]);
  });
});

describe("what answers a question", () => {
  it("is one text: what was picked, a line each, then the words under it", () => {
    expect([
      answerOf(["Tabs"], ""),
      answerOf(["Tabs", "Spaces"], "  In Go.\nElse none. "),
      answerOf([], " my own words "),
      answerOf(["Tabs"], " \n"),
    ]).toEqual(["Tabs", "Tabs\nSpaces\n\nIn Go.\nElse none.", " my own words ", "Tabs"]);
  });
});
