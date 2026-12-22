import type { AgentSummary } from "./agent.ts";
import type { AgentDetailsProps } from "./AgentDetails.tsx";

/** A worker at work in a project, or what `over` makes of it. */
export const agentSummary = (over: Partial<AgentSummary> = {}): AgentSummary => ({
  name: "lark-3",
  state: "running",
  activity: "working",
  needsYou: false,
  role: "worker",
  project: "lark",
  cwd: "/home/ada/src/lark",
  harness: "claude-code",
  ...over,
});

/** The clock the fixtures' times are counted to. */
export const NOW = Date.parse("2026-12-20T10:05:00Z");

/** `seconds` before `NOW`, as the protocol writes a time. */
export const ago = (seconds: number) => new Date(NOW - seconds * 1000).toISOString();

const nothing = () => undefined;

/** What Details is given for an agent that has reported everything, or what `over` makes of it. */
export function agentDetails(
  over: Partial<Omit<AgentDetailsProps, "agent">> & {
    agent?: Partial<AgentDetailsProps["agent"]>;
  } = {},
): AgentDetailsProps {
  const { agent, ...rest } = over;
  return {
    agent: {
      name: "lark-3",
      state: "running",
      harness: "claude-code",
      model: "opus",
      role: "worker",
      startedBy: { id: "agent_lead", label: "lark-lead" },
      contextUsedPercent: 41,
      lastStartedAt: ago(7200),
      cwd: "/home/ada/src/lark",
      ...agent,
    },
    now: NOW,
    onRename: () => Promise.resolve(null),
    shells: [],
    commands: ["close", "respawn", "signal"],
    resumable: true,
    pending: false,
    closeUnconfirmed: false,
    onRespawn: nothing,
    onRelaunch: nothing,
    onClose: nothing,
    onForceClose: nothing,
    messages: [],
    messageCount: 0,
    ...rest,
  };
}

/** Two messages, the newest first, the older refused by the harness it was for. */
export const MESSAGES: AgentDetailsProps["messages"] = [
  {
    id: "obs_2",
    direction: "received",
    otherLabel: "lark-lead",
    summary: "Take the cursor bug next; the plan is signed off.",
    at: ago(30),
    accepted: true,
  },
  {
    id: "obs_1",
    direction: "sent",
    otherLabel: "lark-rev",
    summary: "Ready for review: the replay step and its tests.",
    at: ago(600),
    accepted: false,
  },
];

/** One shell with a program running, one at its prompt, and one already gone. */
export const SHELLS: AgentDetailsProps["shells"] = [
  { id: "term_dev", label: "dev server", state: "running", program: "pnpm dev" },
  { id: "term_git", label: "git", state: "running", program: null },
  { id: "term_old", label: "old logs", state: "lost", program: null },
];
