import { describe, expect, it } from "vitest";
import { withBreaks } from "./lines.ts";

/** Which lines of `text` keep their break. */
const kept = (text: string) =>
  withBreaks(text)
    .split("\n")
    .filter((line) => line.endsWith("  "))
    .map((line) => line.trim());

const WRAPPED = `You lead a body of work: break it into tasks, start an agent for
each, answer what they ask and deliver the whole of it to the one
who asked for it. Nothing of it is left undone, and what you put
off is written down.
Start one with a preset:
bazhen agents start --preset worker
and read what it says before you go on with whatever comes next.`;

describe("the lines of a text", () => {
  it("run on where only wrapping broke them, and stay where they were broken on purpose", () => {
    expect(kept(WRAPPED)).toEqual([
      "off is written down.",
      "Start one with a preset:",
      "bazhen agents start --preset worker",
    ]);
  });

  it("are left as they are in a block of code", () => {
    expect(kept("Run:\n```\none\ntwo\n```\nThen stop.\nOr go on.")).toEqual(["Run:", "Then stop."]);
  });

  it("all stay in a text nothing wrapped", () => {
    const text = "One rule.\nAnother rule.\n\nA last one.";
    expect(kept(text)).toEqual(["One rule."]);
  });
});
