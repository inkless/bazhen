import type {
  AgentMessage,
  BackgroundItem,
  ListedLauncher,
  ObservedRow,
  ViewBody,
} from "@bazhen/protocol/web";
import type { AgentCard, AgentLive, ShellRow } from "../../subjects/agent.ts";
import type { AgentSummary } from "./agent.ts";
import type { ContextUse } from "./context.ts";
import type { AgentDetailsProps } from "./AgentDetails.tsx";

/** A worker at work in a project, or what `over` makes of it. */
export const agentSummary = (over: Partial<AgentSummary> = {}): AgentSummary => ({
  label: "@lark-3",
  state: "running",
  activity: "working",
  needsYou: false,
  remote: false,
  preset: "worker",
  project: "lark",
  cwd: "/home/ada/src/lark",
  harness: "claude-code",
  launcher: null,
  starting: null,
  ...over,
});

/** The clock the fixtures' times are counted to. */
export const NOW = Date.parse("2026-12-20T10:05:00Z");

/** `seconds` before `NOW`, as the protocol writes a time. */
export const ago = (seconds: number) => new Date(NOW - seconds * 1000).toISOString();

const nothing = () => undefined;

/** A launcher nobody has started an agent through, or what `over` makes of it. */
export const listedLauncher = (over: Partial<ListedLauncher> = {}): ListedLauncher => ({
  name: "claude-gateway",
  harness: "claude-code",
  command: ["wrapper", "claude"],
  models: ["some-model"],
  remote: false,
  started: "no",
  digest: "a".repeat(64),
  problem: null,
  ...over,
});

/** 142k tokens of the 300k its launch set, in a window of a million, or what `over` makes of it. */
export const contextUse = (over: Partial<ContextUse> = {}): ContextUse => ({
  harness: "claude-code",
  percent: 47,
  tokens: 142_000,
  windowTokens: 1_000_000,
  shortensAt: 300_000,
  ...over,
});

/** What Details is given for an agent that has reported everything, or what `over` makes of it. */
export function agentDetails(
  over: Partial<Omit<AgentDetailsProps, "agent">> & {
    agent?: Partial<AgentDetailsProps["agent"]>;
  } = {},
): AgentDetailsProps {
  const { agent, ...rest } = over;
  return {
    agent: {
      id: "agent_lark3",
      name: "lark-3",
      label: "@lark-3",
      pinned: false,
      state: "running",
      harness: "claude-code",
      launcher: null,
      model: "opus",
      effort: null,
      preset: "worker",
      told: { status: "ready", answer: { kind: "told", parts: [], today: "same", minimal: false } },
      startedBy: { id: "agent_lead", label: "@lark-lead" },
      waitsOn: null,
      tasks: [],
      project: "lark",
      notes: null,
      context: contextUse(),
      tokensHeld: 142_000,
      lastStartedAt: ago(7200),
      cwd: "/home/ada/src/lark",
      remote: null,
      away: null,
      attachCommand: null,
      ...agent,
    },
    now: NOW,
    onRename: () => Promise.resolve(null),
    onPin: nothing,
    shells: [],
    unlisted: 0,
    found: [],
    commands: ["close", "respawn", "signal"],
    activity: "working",
    background: null,
    launcher: null,
    onReadLauncher: nothing,
    isReadingLauncher: false,
    launcherUnread: null,
    resumable: true,
    isRemote: false,
    pending: false,
    closeUnconfirmed: false,
    restartRefused: false,
    onRespawn: nothing,
    onRestart: nothing,
    onRestartAnswered: nothing,
    onRelaunch: nothing,
    onClose: nothing,
    onForceClose: nothing,
    mail: mailOf([]),
    ...rest,
  };
}

/** The messages section's `messages`, all there are, or what `over` makes of it. */
export const mailOf = (
  messages: AgentDetailsProps["mail"]["messages"],
  over: Partial<AgentDetailsProps["mail"]> = {},
): AgentDetailsProps["mail"] => ({
  messages,
  count: messages.length,
  older: "none",
  onOlder: nothing,
  isReading: false,
  unread: null,
  ...over,
});

/** A message of more lines than its first. */
export const WHOLE = `Hold the merge until the cursor test has run twice.

It passed once and failed once on the same commit:
- the first run took 4 s
- the second gave up after 30 s, before the stream was open again

Look at what the test waits for before you change the code.`;

/** Two messages, the newest first, the older refused by the harness it was for. */
export const MESSAGES: AgentDetailsProps["mail"]["messages"] = [
  {
    id: "obs_2",
    direction: "received",
    otherLabel: "@lark-lead",
    summary: "Take the cursor bug next; the plan is signed off.",
    text: null,
    at: ago(30),
    via: "SendMessage",
    trouble: null,
    untaken: null,
  },
  {
    id: "obs_1",
    direction: "sent",
    otherLabel: "@lark-rev",
    summary: "Ready for review: the replay step and its tests.",
    text: null,
    at: ago(600),
    via: "SendMessage",
    trouble: "refused",
    untaken: null,
  },
];

/** One of each kind there is, the newest first. */
export const EVERY_MESSAGE: AgentDetailsProps["mail"]["messages"] = [
  {
    id: "msg_4",
    direction: "received",
    otherLabel: "@lark-lead",
    summary: "Hold the merge until the cursor test has run twice. …",
    text: WHOLE,
    at: ago(10),
    via: null,
    trouble: "waiting",
    untaken: null,
  },
  {
    id: "msg_5",
    direction: "received",
    otherLabel: "you",
    summary: "ok",
    text: "ok",
    at: ago(20),
    via: "Needs you",
    trouble: null,
    untaken: null,
  },
  {
    id: "msg_3",
    direction: "received",
    otherLabel: "Bazhen",
    summary: 'You were given the task "Resume a stream from its cursor".',
    text: 'You were given the task "Resume a stream from its cursor".',
    at: ago(25),
    via: null,
    trouble: null,
    untaken: null,
  },
  ...MESSAGES,
  {
    id: "msg_2",
    direction: "sent",
    otherLabel: "@lark-old (3f9a2c)",
    summary:
      "The replay step now reads its cursor from the snapshot, so a stream that drops picks up where it was.",
    text: "The replay step now reads its cursor from the snapshot, so a stream that drops picks up where it was.",
    at: ago(3600),
    via: null,
    trouble: "undelivered",
    untaken: null,
  },
  {
    id: "msg_1",
    direction: "to-itself",
    otherLabel: "@lark-3",
    summary: "Rerun the whole suite once the fixtures have moved.",
    text: "Rerun the whole suite once the fixtures have moved.",
    at: ago(7200),
    via: null,
    trouble: null,
    untaken: null,
  },
];

/** To and from agents of another computer, one in each state that shows. */
export const AWAY_MESSAGES: AgentDetailsProps["mail"]["messages"] = [
  {
    id: "msg_a6",
    direction: "sent",
    otherLabel: "@fix-login on mac",
    summary: "The token test fails here too. Can you see why on your side?",
    text: "The token test fails here too. Can you see why on your side?",
    at: ago(12),
    via: null,
    trouble: "waits-here",
    untaken: null,
  },
  {
    id: "msg_a5",
    direction: "sent",
    otherLabel: "@fix-login on mac",
    summary: "It builds on Linux.",
    text: "It builds on Linux.",
    at: ago(90),
    via: null,
    trouble: "unread-there",
    untaken: null,
  },
  {
    id: "msg_a4",
    direction: "received",
    otherLabel: "@fix-login on mac",
    summary: "Does the login change build on Linux?",
    text: "Does the login change build on Linux?",
    at: ago(300),
    via: null,
    trouble: null,
    untaken: null,
  },
  {
    id: "msg_a3",
    direction: "sent",
    otherLabel: "@fix-logn on mac",
    summary: "I take the login change on Linux.",
    text: "I take the login change on Linux.",
    at: ago(420),
    via: null,
    trouble: "undelivered",
    untaken: "no_agent",
  },
];

/** One shell with a program running, one at its prompt, and one already gone. */
export const SHELLS: AgentDetailsProps["shells"] = [
  { id: "term_dev", label: "dev server", state: "running", program: "pnpm dev" },
  { id: "term_git", label: "git", state: "running", program: null },
  { id: "term_old", label: "old logs", state: "lost", program: null },
];

/** An id of `kind` as the daemon writes one. */
export const wireId = (kind: string, n: number) =>
  `${kind}_${"0".repeat(12)}7${"0".repeat(3)}8${String(n).padStart(15, "0")}`;

/** The worker at work, as its view's card has it, or what `over` makes of it. */
export const wireCard = (over: Partial<AgentCard> = {}): AgentCard => ({
  id: wireId("agent", 1),
  name: "lark-3",
  environmentId: wireId("env", 1),
  harness: "claude-code",
  project: "lark",
  cwd: "/home/ada/src/lark",
  state: "running",
  terminalId: wireId("term", 1),
  terminalState: "running",
  generation: 3,
  externalRef: null,
  exit: null,
  theme: "dark",
  themes: ["light", "dark"],
  attachCommand: null,
  commands: ["close", "respawn", "signal"],
  resumable: true,
  canOpenShell: true,
  launchedBy: wireId("agent", 2),
  launchedByLabel: "@lark-lead",
  headline: null,
  needsRestart: null,
  model: "opus",
  compactWindowTokens: null,
  permissionMode: null,
  effort: null,
  launcher: null,
  labels: { preset: "worker" },
  promptChanged: false,
  remote: null,
  startRequestedAt: null,
  starting: null,
  lastStartedAt: ago(7200),
  ...over,
});

/** What it is doing and has used. */
export const wireLive = (percent = 41): AgentLive => ({
  id: wireId("agent", 1),
  activity: { value: "working", source: "native", confidence: 1, observedAt: ago(5) },
  usage: { contextUsedPercent: percent },
  listening: true,
  background: null,
});

/** A shell of it, running `command` or at its prompt. */
export const wireShell = (
  n: number,
  command: string | null,
  over: Partial<ShellRow> = {},
): ShellRow => ({
  id: wireId("term", 10 + n),
  environmentId: wireId("env", 1),
  state: "running",
  generation: 1,
  cwd: "/home/ada/src/lark",
  currentCwd: null,
  failure: null,
  givenUp: false,
  givesUpAt: null,
  lastCommand: null,
  openedAt: ago(3600),
  started: true,
  linkedAgentId: wireId("agent", 1),
  linkedAgentLabel: "@lark-worker",
  name: `shell ${n}`,
  foreground: command === null ? null : { command, since: ago(60) },
  theme: "dark",
  attachCommand: null,
  commands: ["close"],
  retypeable: false,
  needsRestart: null,
  label: command === null ? `shell ${n}` : `shell ${n} · ${command}`,
  busy: command !== null,
  ...over,
});

/** A message it was sent. */
export const wireMessage = (n: number): ObservedRow => ({
  id: wireId("obs", n),
  direction: "received",
  otherId: wireId("agent", 2),
  otherLabel: "@lark-lead",
  summary: "Take the cursor bug next; the plan is signed off.",
  accepted: true,
  at: ago(30 * n),
});

/** A page of `messages`, the newest first, as the daemon answers with it. */
export const messagesPage = (
  messages: readonly (AgentMessage | ObservedRow)[],
  { count = messages.length, next = null as number | null } = {},
) => ({
  messages: messages.map((message) => ({ went: "to" in message ? "mailed" : "observed", message })),
  count,
  next,
});

/** The body of the agent's view. */
export const agentBody = ({
  card = wireCard(),
  live = wireLive(),
  shells = [],
  observedCount = 0,
  fields = {},
}: {
  card?: AgentCard;
  live?: AgentLive;
  shells?: ShellRow[];
  observedCount?: number;
  fields?: ViewBody["fields"];
} = {}): ViewBody => ({
  fields: {
    observedCount,
    attentionCount: 0,
    shellCount: shells.length,
    ...fields,
  },
  lists: { agent: [card], live: [live], shells, attention: [], observed: [] },
});

/** One thing an agent has in the background. */
export const backgroundItem = (
  kind: BackgroundItem["kind"],
  over: Partial<BackgroundItem> = {},
): BackgroundItem => ({
  id: "b1",
  kind,
  title: "Run the suite in a container",
  command: kind === "shell" || kind === "monitor" ? "make test-real ARGS=rust | tail -60" : null,
  nextAt: null,
  repeats: false,
  ...over,
});
