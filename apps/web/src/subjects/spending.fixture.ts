import type { Spending, SpendingAgent, SpendingAmount, SpendingProject } from "./spending.ts";
import { wireId } from "./subjects.fixture.ts";

/** An amount of so many dollars and tokens, each made up. */
export const spent = (dollars: number, tokens = 0): SpendingAmount => ({
  usdMicros: Math.round(dollars * 1_000_000),
  inputTokens: tokens,
  cachedInputTokens: 0,
  outputTokens: 0,
});

/** The `n`th agent, running in larkspur on Claude Code, or what `over` makes of it. */
export const spender = (
  n: number,
  name: string,
  amount: SpendingAmount | null,
  over: Partial<SpendingAgent> = {},
): SpendingAgent => ({
  id: wireId("agent", n),
  name,
  project: "larkspur",
  harness: "claude-code",
  state: "running",
  spent: amount,
  ...over,
});

/** What `agents` of a project spent together. */
export const spentIn = (
  project: string | null,
  agents: number,
  amount: SpendingAmount,
  over: Partial<SpendingProject> = {},
): SpendingProject => ({ project, agents, spent: amount, unknown: 0, spentNothing: 0, ...over });

/** The days that end on December 28, one for each of `amounts`. */
export const daysOf = (amounts: readonly SpendingAmount[]) =>
  amounts.map((amount, at) => {
    const day = new Date(Date.UTC(2026, 11, 28 - (amounts.length - 1 - at)));
    return { day: day.toISOString().slice(0, 10), spent: amount };
  });

/** Seven days of three projects' agents, of every kind there is. */
export const WEEK: Spending = {
  total: spent(428.4, 1_140_000),
  days: daysOf([0, 0.4, 38, 12, 96, 171, 111].map((dollars, at) => spent(dollars, at * 1000))),
  projects: [
    spentIn("larkspur", 5, spent(381, 1_140_000), { unknown: 1, spentNothing: 3 }),
    spentIn(null, 2, spent(43)),
    spentIn("", 1, spent(4.2)),
    spentIn("quince", 1, spent(0.2)),
  ],
  agents: [
    spender(1, "lark-lead", spent(212)),
    spender(2, "LK-214", spent(127), { state: "closed" }),
    spender(3, "LK-209", spent(43), { project: null, state: null }),
    spender(4, "LK-221", spent(42)),
    spender(5, "scratch", spent(4.2), { project: "" }),
    spender(6, "QN-7", spent(0.2), { project: "quince" }),
    spender(7, "LK-230", spent(0, 1_140_000), { harness: "codex" }),
    spender(8, "LK-231", null, { harness: "opencode" }),
  ],
  agentCount: 9,
};
