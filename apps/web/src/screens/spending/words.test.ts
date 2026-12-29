import { describe, expect, it } from "vitest";
import { spent, spentIn } from "../../subjects/spending.fixture.ts";
import type { Spending } from "../../subjects/spending.ts";
import {
  agentsIn,
  amountOverBar,
  amountSaid,
  dayName,
  headlineOf,
  notesOf,
  unitOf,
} from "./words.ts";

const of = (total: Spending["total"], unknown = 0) => ({
  total,
  projects: [spentIn("larkspur", 3, total, { unknown })],
});

describe("an amount", () => {
  it("is in whole dollars, and never nothing for what cost something", () => {
    const dollars = [0, 0.004, 0.99, 1.49, 1.5, 1234.5].map((n) => amountSaid(spent(n), "dollars"));
    expect(dollars).toEqual(["$0", "under $1", "under $1", "$1", "$2", "$1,235"]);
  });

  it("are cut over a day's bar, so that seven fit side by side on a phone", () => {
    const said = [0, 0.4, 38, 9999, 12_345].map((n) => amountOverBar(spent(n), "dollars"));
    expect([...said, amountOverBar(spent(0, 210_000), "tokens")]).toEqual([
      "$0",
      "<$1",
      "$38",
      "$9,999",
      "$12.3K",
      "210.0K",
    ]);
  });

  it("is in tokens cut short, as the command says them", () => {
    const tokens = [0, 999, 12_390, 1_199_999].map((n) => amountSaid(spent(0, n), "tokens"));
    expect(tokens).toEqual(["0", "999", "12.3K", "1.1M"]);
  });

  it("is counted in dollars where there are any, and else in tokens", () => {
    expect([spent(1, 5), spent(0, 5), spent(0)].map(unitOf)).toEqual([
      "dollars",
      "tokens",
      "dollars",
    ]);
  });
});

describe("the headline", () => {
  it("says about how much in which days, and never $0 where it isn't known", () => {
    const said = [
      headlineOf(of(spent(1234)), "in 7 days"),
      headlineOf(of(spent(0.3)), "today"),
      headlineOf(of(spent(0, 1_100_000)), "today"),
      headlineOf(of(spent(0)), "in 30 days"),
      headlineOf(of(spent(0), 2), "in 30 days"),
    ];
    expect(said).toEqual([
      "About $1,234 in 7 days",
      "Under $1 today",
      "1.1M tokens today",
      "Nothing spent in 30 days",
      "Not known in 30 days",
    ]);
  });

  it("is followed by what the amount is and what isn't in it", () => {
    expect(notesOf(of(spent(12, 1_100_000), 2))).toEqual([
      "Claude Code’s own estimate at list price. A guide, not your bill: with a subscription you don’t pay this.",
      "Not in it: 1.1M tokens of Codex, which gives no dollars.",
      "Not in it: 2 agents that don’t say what they spend.",
    ]);
    expect(notesOf(of(spent(0, 5), 1))).toEqual([
      "Codex gives tokens, no dollars.",
      "Not in it: 1 agent that doesn’t say what it spends.",
    ]);
    expect(notesOf(of(spent(0), 1))).toEqual(["1 agent doesn’t say what it spends."]);
    expect(notesOf(of(spent(0)))).toEqual([]);
  });
});

describe("a project's agents", () => {
  it("are those listed, with how many aren't known and how many more spent nothing", () => {
    const said = [
      spentIn("a", 1, spent(1)),
      spentIn("a", 5, spent(1), { unknown: 1, spentNothing: 3 }),
      spentIn("a", 2, spent(0), { unknown: 2 }),
      spentIn(null, 9, spent(4)),
      spentIn(null, 1, spent(4)),
      spentIn("a", 2, spent(4, 1_100_000)),
    ].map((project) => agentsIn(project, "dollars"));
    expect(said).toEqual([
      "1 agent",
      "5 agents, 1 of them not known, 3 more spent nothing",
      "2 agents",
      "9 agents, their project isn’t known",
      "1 agent, its project isn’t known",
      "2 agents · also 1.1M tokens",
    ]);
  });
});

describe("a day", () => {
  it("is named by its weekday, and by its month where there are many", () => {
    expect([dayName("2026-12-27", "short"), dayName("2026-12-01", "long")]).toEqual([
      "Sun 27",
      "Tuesday, December 1",
    ]);
    expect(dayName("2026-12-01", "date")).toBe("Dec 1");
  });
});
