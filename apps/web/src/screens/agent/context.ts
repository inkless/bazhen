import type { HarnessId } from "@bazhen/protocol/web";
import type { AgentCard, AgentLive } from "../../subjects/agent.ts";

/** How full an agent's context is, as its harness reports it. */
export type ContextUse = {
  harness: HarnessId;
  percent: number;
  /** The tokens it holds, to the nearest thousand; null where they aren't known. */
  tokens: number | null;
  /** What its model's window takes; null where that isn't known. */
  windowTokens: number | null;
  /** The size its launch set for its conversation to be shortened at; null for the harness's own. */
  shortensAt: number | null;
};

/** The percent from which on it tells what size it is of. */
const TELLS_SIZE_FROM = 5;

/** The steps a size worked out is rounded to, the first that fits taken. */
const STEPS = [100_000, 50_000, 10_000, 1000];

/** `tokens` in thousands or millions, such as 142k or 1M. */
const short = (tokens: number) =>
  tokens < 999_500
    ? `${Math.round(tokens / 1000)}k`
    : `${(tokens / 1_000_000).toFixed(1).replace(/\.0$/, "")}M`;

/** The size `percent` is of, and whether it is worked out; null where it can't be told. */
function sizeOf(
  { harness, percent, windowTokens, shortensAt }: ContextUse,
  tokens: number,
): { size: number; about: boolean } | null {
  // Half a percent and half a thousand tokens are what the two were rounded by.
  const fits = (size: number) =>
    Math.abs(Math.min(100, (100 * tokens) / size) - percent) <= 0.5 + 50_000 / size;
  // Claude Code's percent is of the size it shortens at, in older versions of the window. Codex's
  // is always of the window.
  const known = harness === "codex" ? [windowTokens] : [shortensAt, windowTokens];
  const size = known.find((each) => each !== null && fits(each));
  if (size != null) return { size, about: false };
  if (percent < TELLS_SIZE_FROM || percent >= 100) return null;
  const worked = STEPS.map((step) => Math.round((100 * tokens) / percent / step) * step).find(
    (each) => each > 0 && each <= (windowTokens ?? Infinity) && fits(each),
  );
  return worked === undefined ? null : { size: worked, about: true };
}

/** What `usage` says of how full the context of the agent on `card` is; null where it doesn't. */
export function contextOf(
  { harness, compactWindowTokens }: Pick<AgentCard, "harness" | "compactWindowTokens">,
  usage: AgentLive["usage"] | undefined,
): ContextUse | null {
  if (usage?.contextUsedPercent === undefined) return null;
  return {
    harness,
    percent: usage.contextUsedPercent,
    tokens: usage.contextUsedTokens ?? null,
    windowTokens: usage.contextWindowTokens ?? null,
    shortensAt: compactWindowTokens,
  };
}

/** Why there is no percent of an agent's context to show, by the tokens it was last said to hold. */
export function noPercentSaid(harness: HarnessId, tokensHeld: number | null): string {
  if (harness === "opencode") return "Not reported by opencode";
  if (tokensHeld !== null) return `${short(tokensHeld)} tokens, of a size Bazhen doesn't know`;
  return "Not known yet";
}

/** The words for an agent's context: its figure, and the sizes behind it where there is more to say. */
export function contextSaid(use: ContextUse): { figure: string; sizes: string | null } {
  const percent = `${Math.round(use.percent)}%`;
  const { tokens, windowTokens } = use;
  if (tokens === null) return { figure: percent, sizes: null };
  const of = sizeOf(use, tokens);
  const window = windowTokens === null ? null : `window ${short(windowTokens)}`;
  if (of === null) {
    const sizes = window === null ? null : window.replace("w", "W");
    return { figure: `${percent} · ${short(tokens)} tokens`, sizes };
  }
  const figure = `${percent} · ${short(tokens)} of ${short(of.size)} tokens`;
  if (of.size === windowTokens) return { figure, sizes: null };
  const shortened = `Shortened at ${of.about ? "about " : ""}${short(of.size)}`;
  return { figure, sizes: [shortened, window].filter((part) => part !== null).join(", ") };
}
