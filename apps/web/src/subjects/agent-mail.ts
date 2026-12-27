import {
  type AgentMessage,
  AgentMessagesResponse,
  type MailboxState,
  ObservedTextResponse,
} from "@bazhen/protocol/web";
import { useEffect, useMemo, useRef, useState } from "react";
import { useAnswer } from "../store/answer.ts";
import { useStores } from "../store/hooks.ts";
import { agentLabel, shortId } from "./agent-name.tsx";
import type { AgentCard, AgentDetail } from "./agent.ts";
import { useFleet } from "./fleet.ts";
import { cardRead } from "./launch.ts";
import { refusalOf } from "./refusal.ts";

/** Why a message may not have reached the agent it was for. */
export type MailTrouble = "refused" | "undelivered" | "waiting";

/** One message an agent sent or was sent, whichever way it went. */
export interface AgentMail {
  readonly id: string;
  readonly direction: "sent" | "received" | "to-itself";
  /** The other agent, Bazhen, or "you". */
  readonly otherLabel: string;
  /** Its first line, cut: someone else's words, so drawn as text and never as markup. */
  readonly summary: string;
  /** All of it, or null for one of SendMessage's, whose text `useObservedText` asks for. */
  readonly text: string | null;
  readonly at: string;
  /** Where it was sent, or null for one sent with Bazhen's own command, as most are. */
  readonly via: "SendMessage" | "Needs you" | null;
  readonly trouble: MailTrouble | null;
}

export interface AgentMessages {
  /** The newest of them, the newest first. */
  readonly messages: readonly AgentMail[];
  readonly count: number;
  /** There may be more than `count`: the daemon answers with no more of the mailbox. */
  readonly isMore: boolean;
  /** The mailbox hasn't answered yet, so the rest is of SendMessage's alone. */
  readonly isReading: boolean;
  /** Why the mailbox couldn't be read last, or null. */
  readonly error: unknown;
}

/** Whether the page is in sight, as the host says. */
export interface Sight {
  readonly shown: () => boolean;
  readonly onShown: (listener: () => void) => () => void;
}

/** What of an agent its messages are joined from. */
export type MailedAgent = Pick<AgentDetail, "live" | "messages" | "messageCount"> & {
  readonly card: Pick<AgentCard, "id" | "state">;
};

/** The most listed, as the `agent` view lists of SendMessage's. */
const MOST_LISTED = 40;

/** The most of the mailbox the daemon answers with. */
const MOST_ANSWERED = 200;

/** The most code points kept of a first line. */
const MOST_SUMMARY = 120;

/** How often the mailbox is read again: no view says that it changed. */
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

/** The first line with anything on it, with a "…" where more was said. */
function firstLine(text: string): string {
  const whole = text.trim();
  const [line = ""] = whole.split("\n", 1);
  const kept = Array.from(line.trimEnd()).slice(0, MOST_SUMMARY).join("");
  if (kept === whole) return whole;
  // Apart from the line's own full stop, or the two read as four dots.
  return kept.endsWith(".") ? `${kept} …` : `${kept}…`;
}

type Mailbox = {
  readonly id: string;
  /** Null before the first answer. */
  readonly messages: readonly AgentMessage[] | null;
  readonly error: unknown;
};

/**
 * The agent's mailbox, read as this is drawn, each time `moved` changes, the daemon is reached or
 * the page comes in sight, and every `everyMs` between; never while the page is out of sight or
 * `isGone`. A read that fails leaves what was read before.
 */
function useMailbox(
  id: string,
  moved: string,
  isGone: boolean,
  { shown, onShown }: Sight,
  everyMs: number,
): Mailbox {
  const { client } = useStores();
  const [last, setLast] = useState<Mailbox>({ id, messages: null, error: null });
  const again = useRef<() => void>(() => undefined);
  useEffect(() => {
    if (isGone) return undefined;
    let reading: AbortController | null = null;
    const ask = () => {
      if (!shown()) return;
      reading?.abort();
      const asking = new AbortController();
      reading = asking;
      const { signal } = asking;
      const path = `/v1/agents/${encodeURIComponent(id)}/messages`;
      client.get(path, AgentMessagesResponse, { signal }).then(
        ({ messages }) => {
          if (signal.aborted) return;
          reading = null;
          setLast({ id, messages, error: null });
        },
        (error: unknown) => {
          if (signal.aborted) return;
          reading = null;
          setLast((held) => ({ id, messages: held.id === id ? held.messages : null, error }));
        },
      );
    };
    ask();
    again.current = ask;
    const timer = setInterval(() => {
      // One still under way is left to answer, or a slow daemon would never be heard.
      if (reading === null) ask();
    }, everyMs);
    const stops = [client.onUp(ask), onShown(ask)];
    return () => {
      again.current = () => undefined;
      clearInterval(timer);
      for (const stop of stops) stop();
      reading?.abort();
    };
  }, [client, id, isGone, shown, onShown, everyMs]);
  const was = useRef(moved);
  useEffect(() => {
    if (was.current === moved) return;
    was.current = moved;
    again.current();
  }, [moved]);
  return last.id === id ? last : { id, messages: null, error: null };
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

/** Whether it is known who sent `message`: of one kept from before that was recorded, it isn't. */
const isShown = ({ sender }: AgentMessage) => sender.kind !== "unknown";

/** The other agent a message in the mailbox of the agent of `id` is from or to, or null. */
const otherOf = ({ sender, to }: AgentMessage, id: string) => {
  if (sender.kind !== "agent") return null;
  return sender.agentId === id ? to : sender.agentId;
};

/**
 * What `agent` sent and was sent: with Claude Code's own SendMessage, which its view lists, and
 * through Bazhen, by the person too, which only its mailbox does. No message is in both.
 */
export function useAgentMail(
  agent: MailedAgent,
  isGone: boolean,
  sight: Sight,
  everyMs = READ_EVERY_MS,
): AgentMessages {
  const { card, live, messages: observed, messageCount } = agent;
  const { id } = card;
  // An agent takes its mail as it starts to work, and lets go of it as it ends.
  const moved = `${card.state} ${live?.activity?.value ?? ""}`;
  const mailbox = useMailbox(id, moved, isGone, sight, everyMs);

  const mailed = (mailbox.messages ?? []).filter(isShown);
  const newest = [
    // Newest first, as `observed` is, so that those of one moment keep their order.
    ...mailed.toReversed().map((message) => ({ at: message.sentAt, message })),
    ...observed.map((row) => ({ at: row.at, row })),
  ]
    .toSorted((a, b) => Date.parse(b.at) - Date.parse(a.at))
    .slice(0, MOST_LISTED);
  const labelOf = useAgentLabels(
    newest.flatMap((one) => ("message" in one ? (otherOf(one.message, id) ?? []) : [])),
  );

  return {
    messages: newest.map((one): AgentMail => {
      if ("row" in one) {
        const { direction, otherLabel, summary, at, accepted } = one.row;
        const trouble = accepted ? null : "refused";
        return {
          id: one.row.id,
          direction,
          otherLabel,
          summary,
          text: null,
          at,
          via: "SendMessage",
          trouble,
        };
      }
      const { message, at } = one;
      const other = otherOf(message, id);
      const noAgent = message.sender.kind === "human" ? "you" : "Bazhen";
      const isOwn = message.sender.kind === "agent" && message.sender.agentId === id;
      return {
        id: message.id,
        direction: other === id ? "to-itself" : isOwn ? "sent" : "received",
        otherLabel: other === null ? noAgent : labelOf(other),
        summary: firstLine(message.text),
        text: message.text,
        at,
        via: message.answers === undefined ? null : "Needs you",
        trouble: TROUBLE[message.state],
      };
    }),
    count: (messageCount ?? observed.length) + mailed.length,
    isMore: (mailbox.messages ?? []).length >= MOST_ANSWERED,
    isReading: mailbox.messages === null && mailbox.error === null,
    error: mailbox.error,
  };
}
