import type {
  Attention,
  AttentionKind,
  Notice,
  NoticeDevice,
  StateSnapshot,
} from "@bazhen/protocol/web";
import { agentLabelOf } from "../fleet/model.ts";
import type { Tone } from "@bazhen/web-ui/tone.ts";

export interface InboxRow {
  readonly item: Attention;
  /** The agent it is about, as the page names it. */
  readonly agent: string;
}

/**
 * What each kind says in the inbox, and the tone of its chip: attention for what waits on you,
 * caution for a harness that hasn't answered, danger for a failure, neutral for the rest.
 */
export const KINDS: Readonly<Record<AttentionKind, { label: string; tone: Tone }>> = {
  approval: { label: "Approval", tone: "attention" },
  question: { label: "Question", tone: "attention" },
  failed: { label: "Failed", tone: "danger" },
  undeliverable: { label: "Not delivered", tone: "danger" },
  escalation: { label: "Escalation", tone: "neutral" },
  task_done: { label: "Task done", tone: "neutral" },
  stuck_starting: { label: "Not started", tone: "caution" },
};

/**
 * Approvals, questions and a harness that hasn't come up hold an agent up, so they come first;
 * then failures; then the rest.
 */
const URGENCY: Record<AttentionKind, number> = {
  approval: 0,
  question: 0,
  stuck_starting: 0,
  failed: 1,
  undeliverable: 1,
  escalation: 2,
  task_done: 2,
};

const rowOf = (state: StateSnapshot) => (item: Attention) => ({
  item,
  agent: agentLabelOf(state.agents, item.agentId),
});

const newestFirst = (x: Attention, y: Attention) => y.openedAt.localeCompare(x.openedAt);

/**
 * Whether only the agent's terminal can answer the item: an approval or a question the daemon
 * holds no request for, as when the inbox's wait for an answer has run out.
 */
export const answersInTerminal = (item: Attention) =>
  (item.kind === "approval" || item.kind === "question") && item.actions.length === 0;

/** The open items, the most urgent kind first, and the newest first within a kind. */
export function openRows(state: StateSnapshot, agentId?: string): InboxRow[] {
  return state.attention
    .filter((i) => i.state === "open" && (agentId === undefined || i.agentId === agentId))
    .toSorted((x, y) => URGENCY[x.kind] - URGENCY[y.kind] || newestFirst(x, y))
    .map(rowOf(state));
}

/** The latest closed items, newest first, with how each ended. */
export function closedRows(state: StateSnapshot, limit = 20): InboxRow[] {
  return state.attention
    .filter((i) => i.state === "closed")
    .toSorted(newestFirst)
    .slice(0, limit)
    .map(rowOf(state));
}

/** How long an item has waited, at a glance: "now", "4 min", "3 h", "2 d". */
export function waited(openedAt: string, now: number): string {
  const minutes = Math.floor((now - Date.parse(openedAt)) / 60_000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? `${hours} h` : `${Math.floor(hours / 24)} d`;
}

/** Why a closed item ended, as the inbox says it. */
export const CLOSED: Record<NonNullable<Attention["closeReason"]>, string> = {
  answered: "answered here",
  answered_in_tui: "answered in the terminal",
  timed_out: "left to the terminal",
  superseded: "no longer applies",
  agent_closed: "agent closed",
  stale: "the request is gone",
  replied: "replied",
  dismissed: "dismissed",
  resent: "sent again",
};

/**
 * What the inbox calls each notice kind it knows, and its tone: a device paired is danger, since
 * a pairing nobody here made gives someone else this daemon. A later kind is a plain notice.
 */
const NOTICE_KINDS: ReadonlyMap<string, { label: string; tone: Tone }> = new Map([
  ["device_paired", { label: "New device", tone: "danger" }],
]);

const PLAIN_NOTICE: { label: string; tone: Tone } = { label: "Notice", tone: "neutral" };

export const noticeKind = (kind: string) => NOTICE_KINDS.get(kind) ?? PLAIN_NOTICE;

/**
 * How a closed notice ended, as the inbox says it. The device a dismissal came from is the claim
 * of the shell it ran in, so it is said as a lead: from that device's shell, not by the device.
 */
export function noticeClosed(notice: Notice): string {
  if (notice.closeReason === "revoked") return "device revoked";
  if (notice.closeReason !== "dismissed") return "closed";
  return notice.closedFrom === null
    ? "dismissed on this machine"
    : `dismissed from ${notice.closedFrom.name}'s shell (unverified)`;
}

const newestNoticeFirst = (x: Notice, y: Notice) => y.openedAt.localeCompare(x.openedAt);

/** The open notices, newest first. */
export const openNotices = (state: StateSnapshot): Notice[] =>
  state.notices.filter((n) => n.state === "open").toSorted(newestNoticeFirst);

/** The latest closed notices, newest first. */
export const closedNotices = (state: StateSnapshot, limit = 20): Notice[] =>
  state.notices
    .filter((n) => n.state === "closed")
    .toSorted(newestNoticeFirst)
    .slice(0, limit);

/** Where a device paired from: its origin, and the address it connected from when known. */
export const pairedFrom = (device: NoticeDevice): string =>
  device.address === null ? device.origin : `${device.origin} from ${device.address}`;
