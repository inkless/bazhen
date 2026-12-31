import type { ReactNode } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import type { NeedRow } from "../../subjects/needs-you.ts";
import { firstLineOf } from "./asked-text.ts";
import { spelled } from "./spelled.ts";

/**
 * What a kind of card has of its own. What it is called, its color and what it offers come with each
 * row from the daemon, and the rest is the same for every card.
 */
export interface CardKind {
  /**
   * An agent asks it in its own words: their first line is the title, and as its main answer is words
   * too, their box shows from the start.
   */
  readonly isAsked?: true;
  /** Its harness takes the answers apart, each with its question. */
  readonly takesParts?: true;
  /** The words in its box are why it is denied, unless it offers a reply. */
  readonly takesReason?: true;
  /** What the button says that opens its box. */
  readonly reply?: string;
  /** Where all of it can be read, as it is cut short here. */
  readonly whole?: (row: NeedRow) => string;
  /** What it has under its title. */
  readonly under?: ReactNode;
}

function wholeRequest({ detail }: NeedRow): string {
  const short =
    detail?.input.filter((input) => input.cut).map((input) => spelled(input.name)) ?? [];
  const where = short.length > 0 ? `here, in ${short.join(", ")}` : "here";
  return `This request is cut short ${where}. Read all of it in the agent's terminal before you allow it.`;
}

const TO_PLUGINS = (
  <p className="need-task">
    <RouteLink to={{ name: "settings", at: "plugins" }} className="task-link">
      Plugins in Settings
    </RouteLink>
  </p>
);

const KINDS: ReadonlyMap<string, CardKind> = new Map<string, CardKind>([
  ["question", { isAsked: true, takesParts: true }],
  ["escalation", { isAsked: true }],
  ["approval", { takesReason: true, whole: wholeRequest }],
  [
    "undeliverable",
    {
      reply: "Reply with new text",
      // No screen shows an undelivered message whole.
      whole: () => "This message is cut short here. Whoever sent it has all of it.",
    },
  ],
  ["plugin_confirmed", { under: TO_PLUGINS }],
  ["plugin_stopped", { under: TO_PLUGINS }],
  ["plugin_failed", { under: TO_PLUGINS }],
]);

/** One with nothing of its own, as a kind from a later build is too. */
const PLAIN: CardKind = {};

export const kindOf = ({ kind }: NeedRow): CardKind => KINDS.get(kind) ?? PLAIN;

/** What names a row: what an agent asks by its title, where it has one, and any other whole. */
export const titleOf = (row: NeedRow) =>
  kindOf(row).isAsked ? firstLineOf(row.summary) : row.summary;

/** Whom a row is about, for words away from it: its agent, else what it says, quoted. */
export const whose = (row: NeedRow): ReactNode =>
  row.agentLabel === null ? quoted(row) : <AgentLabel label={row.agentLabel} />;

export const quoted = (row: NeedRow) => `\u201c${titleOf(row)}\u201d`;
