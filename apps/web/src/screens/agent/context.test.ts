import { describe, expect, it } from "vitest";
import { type ContextUse, contextSaid } from "./context.ts";

/** What is said of a Claude Code agent's context in a window of a million, or of what `over` makes. */
const said = (over: Partial<ContextUse>) =>
  Object.values(
    contextSaid({
      harness: "claude-code",
      percent: 47,
      tokens: 142_000,
      windowTokens: 1_000_000,
      shortensAt: null,
      ...over,
    }),
  );

describe("contextSaid", () => {
  it("counts the tokens against the size the agent's launch set, and names the window too", () => {
    expect([
      said({ shortensAt: 300_000 }),
      said({ percent: 100, tokens: 310_000, shortensAt: 300_000 }),
      said({ shortensAt: 300_000, windowTokens: null }),
    ]).toEqual([
      ["47% · 142k of 300k tokens", "Shortened at 300k, window 1M"],
      ["100% · 310k of 300k tokens", "Shortened at 300k, window 1M"],
      ["47% · 142k of 300k tokens", "Shortened at 300k"],
    ]);
  });

  it("counts them against the window where the percent is of that, whatever size was set", () => {
    expect([
      said({ percent: 14 }),
      said({ percent: 14, shortensAt: 300_000 }),
      said({ percent: 3, tokens: 26_000 }),
    ]).toEqual([
      ["14% · 142k of 1M tokens", null],
      ["14% · 142k of 1M tokens", null],
      ["3% · 26k of 1M tokens", null],
    ]);
  });

  it("works out the size where none was set, as the roundest one the percent can be of", () => {
    expect([
      said({ percent: 65, tokens: 260_000 }),
      said({ percent: 50, tokens: 84_000, windowTokens: 200_000 }),
      said({ percent: 65, tokens: 260_000, windowTokens: null }),
    ]).toEqual([
      ["65% · 260k of 400k tokens", "Shortened at about 400k, window 1M"],
      ["50% · 84k of 170k tokens", "Shortened at about 170k, window 200k"],
      ["65% · 260k of 400k tokens", "Shortened at about 400k"],
    ]);
  });

  it("leaves the size out where the percent is too small or too full to tell it, or says one past the window", () => {
    expect([
      said({ percent: 4, tokens: 16_000 }),
      said({ percent: 100, tokens: 400_000 }),
      said({ percent: 10, tokens: 142_000 }),
      said({ percent: 4, tokens: 16_000, windowTokens: null }),
    ]).toEqual([
      ["4% · 16k tokens", "Window 1M"],
      ["100% · 400k tokens", "Window 1M"],
      ["10% · 142k tokens", "Window 1M"],
      ["4% · 16k tokens", null],
    ]);
  });

  it("counts a Codex agent's against its model's window, though a size set is as near", () => {
    const codex = { harness: "codex", windowTokens: 258_400 } as const;
    expect([
      said({ ...codex, percent: 50, tokens: 129_000 }),
      said({ ...codex, percent: 1, tokens: 2000, shortensAt: 200_000 }),
    ]).toEqual([
      ["50% · 129k of 258k tokens", null],
      ["1% · 2k of 258k tokens", null],
    ]);
  });

  it("uses the opencode window when rounding makes the launch size fit too", () => {
    const use = { harness: "opencode", percent: 1, tokens: 6000, shortensAt: 400_000 } as const;
    expect(said(use)).toEqual(["1% · 6k of 1M tokens", null]);
  });

  it("says the percent alone where the tokens aren't known, and a window past a million by a decimal", () => {
    expect([said({ tokens: null }), said({ percent: 14, windowTokens: 1_050_000 })]).toEqual([
      ["47%", null],
      ["14% · 142k of 1.1M tokens", null],
    ]);
  });
});
