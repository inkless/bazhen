import { describe, expect, it } from "vitest";
import {
  answerOf,
  askedOf,
  leftOpen,
  nextOpen,
  partsOf,
  questionFor,
  replyOf,
} from "./asked-text.ts";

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

const ask = (question: string) => ({ question, options: [], many: false });

describe("the answers to several questions", () => {
  const TWO = [ask("Tabs?"), ask("Where?")];
  const [none, tabs, words] = [
    { text: " ", picks: [] },
    { text: "", picks: ["Yes"] },
    { text: "in Go", picks: ["Code", "Docs"] },
  ];

  it("are one text, each under its question, less one with none", () => {
    expect([replyOf(TWO, [tabs, words]), replyOf(TWO, [none, tabs])]).toEqual([
      "Tabs?\nYes\n\nWhere?\nCode\nDocs\n\nin Go",
      "Where?\nYes",
    ]);
    expect([replyOf(TWO.slice(1), [words]), replyOf([], [none])]).toEqual([
      "Code\nDocs\n\nin Go",
      " ",
    ]);
  });

  it("are counted while any is missing", () => {
    expect([leftOpen([none, none, tabs]), leftOpen([tabs, none]), leftOpen([tabs])]).toEqual([
      "2 of 3 have no answer yet",
      "1 of 2 has no answer yet",
      "",
    ]);
  });

  it("are taken apart for a harness, words of blanks alone being none", () => {
    expect(partsOf([words, tabs, none])).toEqual([
      { picks: ["Code", "Docs"], words: "in Go" },
      { picks: ["Yes"] },
      { picks: [] },
    ]);
  });

  it("are picked by number in the question focus is in, else the first still open, else the last", () => {
    const open = [tabs, none, words];
    expect([
      questionFor(open, 2),
      questionFor(open, null),
      questionFor([tabs, words], null),
    ]).toEqual([2, 1, 1]);
    expect([nextOpen(open, 0), nextOpen(open, 2), nextOpen(open, 1), nextOpen([tabs], 0)]).toEqual([
      1,
      1,
      1,
      null,
    ]);
  });
});
