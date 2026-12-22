/** The agent shown last, and the one shown before it, for the key that goes back to it. */
export interface AgentsSeen {
  readonly last: string | null;
  readonly before: string | null;
}

export const NONE_SEEN: AgentsSeen = { last: null, before: null };

/** `seen` once `open` is shown; a page of no agent, as Tasks, leaves it as it was. */
export function seeAgent(seen: AgentsSeen, open: string | null): AgentsSeen {
  if (open === null || open === seen.last) return seen;
  return { last: open, before: seen.last };
}

/** The agent to go back to: the last one shown, or the one before it while that one is open. */
export const agentBack = (seen: AgentsSeen, open: string | null): string | null =>
  open !== null && open === seen.last ? seen.before : seen.last;
