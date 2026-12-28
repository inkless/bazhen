import {
  AgentMessagesResponse,
  type AgentMessage,
  type AwayMessage,
  type AwayRefused,
  type AwayState,
  type ListedMessage,
  type MailboxState,
  ObservedTextResponse,
} from "@bazhen/protocol/web";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useAnswer } from "../store/answer.ts";
import { useStores } from "../store/hooks.ts";
import { agentLabel, atName, shortId } from "./agent-name.tsx";
import type { AgentCard, AgentDetail } from "./agent.ts";
import { useFleet } from "./fleet.ts";
import { cardRead } from "./launch.ts";
import { type Paged, type ReadLists, type ReadPage, usePagedLists } from "./paged.ts";
import { refusalOf } from "./refusal.ts";

/**
 * Why a message may not have reached the agent it was for. One to another computer waits here until
 * that has it, then there until its agent reads it.
 */
export type MailTrouble = "refused" | "undelivered" | "waiting" | "waits-here" | "unread-there";

/** One message an agent sent or was sent, whichever way it went. */
export interface AgentMail {
  readonly id: string;
  readonly direction: "sent" | "received" | "to-itself";
  /** The other agent, on which computer where it isn't this one, Bazhen, or "you". */
  readonly otherLabel: string;
  /** Its first line, cut: someone else's words, so drawn as text and never as markup. */
  readonly summary: string;
  /** All of it, or null for one of SendMessage's, whose text `useObservedText` asks for. */
  readonly text: string | null;
  readonly at: string;
  /** Where it was sent, or null for one sent with Bazhen's own command, as most are. */
  readonly via: "SendMessage" | "Needs you" | null;
  readonly trouble: MailTrouble | null;
  /** Why another computer didn't take it, or null. */
  readonly untaken: AwayRefused | null;
}

export interface AgentMessages {
  /** Those read so far, the newest first. */
  readonly messages: readonly AgentMail[];
  /** How many there are in all. */
  readonly count: number;
  /** Those older than `messages`: none, or how reading the next of them stands. */
  readonly older: "none" | Paged<unknown>["more"];
  readonly onOlder: () => void;
  /** None has been read yet. */
  readonly isReading: boolean;
  /** Why they couldn't be read last, or null. */
  readonly failed: string | null;
}

/** Whether the page is in sight, as the host says. */
export interface Sight {
  readonly shown: () => boolean;
  readonly onShown: (listener: () => void) => () => void;
}

/** What of an agent says whether it may have other messages than were read. */
export type MailedAgent = Pick<AgentDetail, "live" | "messageCount"> & {
  readonly card: Pick<AgentCard, "id" | "state">;
};

/** The most code points kept of a first line. */
const MOST_SUMMARY = 120;

/** How often the messages are read again: no view says that the mailbox changed. */
const READ_EVERY_MS = 10_000;

const TROUBLE: Readonly<Record<MailboxState, MailTrouble | null>> = {
  queued: "waiting",
  offered: "waiting",
  emitted: "waiting",
  queued_in_codex: "waiting",
  seen: null,
  delivered: null,
  undeliverable: "undelivered",
};

const AWAY_TROUBLE: Readonly<Record<AwayState, MailTrouble | null>> = {
  waiting: "waits-here",
  arrived: "unread-there",
  read: null,
  delivered: null,
  gone: "undelivered",
  refused: "undelivered",
};

/** The first line with anything on it, with a "…" where more was said. */
function firstLine(text: string): string {
  const whole = text.trim();
  const [line = ""] = whole.split("\n", 1);
  const kept = Array.from(line.trimEnd()).slice(0, MOST_SUMMARY).join("");
  if (kept === whole) return whole;
  // Apart from the line's own full stop, or the two read as four dots.
  return kept.endsWith(".") ? `${kept} …` : `${kept}…`;
}

/** Resolves once the page comes in sight, or what waits for it is over. */
const cameInSight = (onShown: Sight["onShown"], over: AbortSignal) =>
  new Promise<void>((resolve) => {
    const done = () => {
      stop();
      resolve();
    };
    const stop = onShown(done);
    over.addEventListener("abort", done, { once: true });
  });

/** Reads a page of the messages of the agent of `id`, once the page is in sight. */
const readMessages =
  (id: string, { shown, onShown }: Sight): ReadPage<ListedMessage> =>
  async (client, before, signal) => {
    if (!shown()) {
      await cameInSight(onShown, signal);
      signal.throwIfAborted();
    }
    const query = before === null ? "" : `?before=${before}`;
    const path = `/v1/agents/${encodeURIComponent(id)}/messages${query}`;
    const { messages, count, next } = await client.get(path, AgentMessagesResponse, { signal });
    return { rows: messages, count, next: next === null ? null : String(next) };
  };

const idOf = ({ message }: ListedMessage) => message.id;

/** The one list an agent's messages are. */
const ALL = "all";

/** No message leaves it for another. */
const NOWHERE: ReadonlyMap<string, typeof ALL> = new Map();

/**
 * The messages of the agent of `id`, read as this is drawn, each time `moved` changes, the daemon
 * is reached or the page comes in sight, and every `everyMs` between; never while the page is out
 * of sight or `isGone`. A read that fails leaves what was read before.
 */
function useMessages(
  id: string,
  moved: string,
  isGone: boolean,
  { shown, onShown }: Sight,
  everyMs: number,
) {
  const lists = useMemo(
    () => (isGone ? null : new Map([[ALL, { read: readMessages(id, { shown, onShown }) }]])),
    [id, isGone, shown, onShown],
  );
  const kept = useRef<ReadLists<typeof ALL, ListedMessage> | null>(null);
  const { read, failed, readMore, readAgain } = usePagedLists(id, lists, idOf, NOWHERE, kept);
  useEffect(() => {
    if (isGone) return undefined;
    const timer = setInterval(() => {
      if (shown()) readAgain();
    }, everyMs);
    const stop = onShown(readAgain);
    return () => {
      clearInterval(timer);
      stop();
    };
  }, [isGone, shown, onShown, everyMs, readAgain]);
  const was = useRef(moved);
  useEffect(() => {
    if (was.current === moved) return;
    was.current = moved;
    readAgain();
  }, [moved, readAgain]);
  const onOlder = useCallback(() => readMore(ALL), [readMore]);
  return { list: read?.key === id ? read.lists.get(ALL) : undefined, failed, onOlder };
}

const NONE: ReadonlyMap<string, string> = new Map();

/**
 * What to call each of `ids`: as the fleet has it, else as its card does, else by its short id. A card that
 * couldn't be read is asked for again once the daemon is reached.
 */
function useAgentLabels(ids: readonly string[]): (id: string) => string {
  const { client } = useStores();
  const fleet = useFleet();
  const [read, setRead] = useState(NONE);
  const agents = fleet.status === "loading" ? undefined : fleet.data?.agents;
  const live = useMemo(
    () => new Map((agents ?? []).map((agent) => [agent.id, agentLabel(agent, false)])),
    [agents],
  );
  const unknown =
    fleet.status === "loading"
      ? ""
      : [...new Set(ids)].filter((id) => !live.has(id) && !read.has(id)).join(" ");
  useEffect(() => {
    if (unknown === "") return undefined;
    const leaving = new AbortController();
    const { signal } = leaving;
    const labelRead = async (id: string): Promise<[string, string][]> => {
      const path = `/v1/views/agent?id=${encodeURIComponent(id)}`;
      try {
        const card = await client.get(path, cardRead, { signal });
        return [[id, agentLabel(card, card.state === "closed" || card.state === "failed")]];
      } catch (error) {
        // Any other failure says nothing of the agent, so it is asked for again.
        return refusalOf(error).code === "not_found" ? [[id, shortId(id)]] : [];
      }
    };
    const ask = async () => {
      const found = (await Promise.all(unknown.split(" ").map(labelRead))).flat();
      if (!signal.aborted && found.length > 0) setRead((held) => new Map([...held, ...found]));
    };
    void ask();
    const stop = client.onUp(() => void ask());
    return () => {
      stop();
      leaving.abort();
    };
  }, [client, unknown]);
  return (id) => live.get(id) ?? read.get(id) ?? shortId(id);
}

/** All of what the message `id`, one of SendMessage's, said, and whether its end wasn't kept. */
export const useObservedText = (id: string, onShown: Sight["onShown"]) =>
  useAnswer(`/v1/observed-messages/${encodeURIComponent(id)}`, ObservedTextResponse, onShown).read;

/** The other agent a message in the mailbox of the agent of `id` is from or to, or null. */
const otherOf = ({ sender, to }: AgentMessage, id: string) => {
  if (sender.kind !== "agent") return null;
  return sender.agentId === id ? to : sender.agentId;
};

const AGENT_ID = /^agent_[0-9a-f]{32}$/;

/** An agent of the computer `on`, by its name there, or its id where it has none. */
const labelOn = (agent: string, on: string) =>
  `${AGENT_ID.test(agent) ? shortId(agent) : atName(agent)} on ${on}`;

/** Whom a message no agent here wrote is from. */
function fromOutside({ sender }: AgentMessage): string {
  if (sender.kind === "away") return labelOn(sender.name ?? sender.agentId, sender.on);
  return sender.kind === "human" ? "you" : "Bazhen";
}

/** One sent to an agent of another computer. */
const sentAway = ({ id, on, to, text, state, refused, sentAt }: AwayMessage): AgentMail => ({
  id,
  direction: "sent",
  otherLabel: labelOn(to, on),
  summary: firstLine(text),
  text,
  at: sentAt,
  via: null,
  trouble: AWAY_TROUBLE[state],
  untaken: state === "gone" ? "agent_gone" : (refused ?? null),
});

/** What `agent` sent and was sent, with Claude Code's own SendMessage and through Bazhen. */
export function useAgentMail(
  agent: MailedAgent,
  isGone: boolean,
  sight: Sight,
  everyMs = READ_EVERY_MS,
): AgentMessages {
  const { card, live, messageCount } = agent;
  const { id } = card;
  // An agent takes its mail as it starts to work, and lets go of it as it ends. The count is of
  // SendMessage's, which its view keeps up to date.
  const moved = `${card.state} ${live?.activity?.value ?? ""} ${messageCount}`;
  const { list, failed, onOlder } = useMessages(id, moved, isGone, sight, everyMs);
  const rows = list?.rows ?? [];
  const labelOf = useAgentLabels(
    rows.flatMap((one) => (one.went === "mailed" ? (otherOf(one.message, id) ?? []) : [])),
  );
  return {
    messages: rows.map((one): AgentMail => {
      if (one.went === "away") return sentAway(one.message);
      if (one.went === "observed") {
        const { direction, otherLabel, summary, at, accepted } = one.message;
        return {
          id: one.message.id,
          direction,
          otherLabel,
          summary,
          text: null,
          at,
          via: "SendMessage",
          trouble: accepted ? null : "refused",
          untaken: null,
        };
      }
      const { message } = one;
      const other = otherOf(message, id);
      const isOwn = message.sender.kind === "agent" && message.sender.agentId === id;
      return {
        id: message.id,
        direction: other === id ? "to-itself" : isOwn ? "sent" : "received",
        otherLabel: other === null ? fromOutside(message) : labelOf(other),
        summary: firstLine(message.text),
        text: message.text,
        at: message.sentAt,
        via: message.answers === undefined ? null : "Needs you",
        trouble: TROUBLE[message.state],
        untaken: null,
      };
    }),
    count: list?.count ?? 0,
    older: list === undefined || list.next === null ? "none" : list.more,
    onOlder,
    isReading: list === undefined && failed === null,
    failed,
  };
}
