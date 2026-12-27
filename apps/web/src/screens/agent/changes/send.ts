import type { Comment } from "../../../subjects/comments.ts";
import type { Send, TurnWatch } from "../../../subjects/sends.ts";
import type { Said } from "../../../terminal/say-to-claude.ts";
import { type Message, wholeOf } from "./message.ts";

type Came = Exclude<Send, { status: "sending" }>;

/** What a send does its work by. */
export interface Ways {
  readonly begin: () => boolean;
  readonly end: (came: Came) => void;
  readonly last: () => Send | null;
  readonly take: (sent: readonly Comment[]) => void;
  /** Hands `body` to the daemon's mailbox; the same words under the same `key` arrive once. */
  readonly post: (body: string, key: string) => Promise<unknown>;
  readonly newKey: () => string;
  /** Says it in the agent's own terminal. */
  readonly say: (message: Message) => Promise<Said>;
  readonly watchTurn: () => TurnWatch;
  readonly whyNot: (error: unknown) => string;
  readonly now: () => number;
}

/** How long after a message left the prompt its turn may take to be told of. */
const BEGINS_WITHIN_MS = 5000;

/** By the daemon's mailbox, which Codex takes as the person's own words and never as an answer. */
async function byMail(ways: Ways, message: Message, last: Send | null): Promise<Came | null> {
  const body = wholeOf(message);
  const key = last?.status === "refused" && last.body === body ? last.key : ways.newKey();
  try {
    await ways.post(body, key);
    return null;
  } catch (error) {
    return { status: "refused", why: ways.whyNot(error), key, body };
  }
}

/** By its terminal, as mail reaches Claude Code marked as no word of the person's. */
async function byPrompt(ways: Ways, message: Message): Promise<Came | null> {
  const turn = ways.watchTurn();
  try {
    const said = await ways.say(message);
    if (said !== "left") return { status: said };
    return (await turn.began(BEGINS_WITHIN_MS)) ? null : { status: "unsure" };
  } finally {
    turn.stop();
  }
}

/**
 * Sends `comments` as `message`, and takes them out only once they are known to have arrived. It
 * never tries again by itself: what may have arrived would arrive twice.
 */
export async function sendComments(
  ways: Ways,
  by: "mail" | "prompt",
  message: Message,
  comments: readonly Comment[],
): Promise<void> {
  const last = ways.last();
  if (!ways.begin()) return;
  let came: Came | null = { status: "unsure" };
  try {
    came = await (by === "mail" ? byMail(ways, message, last) : byPrompt(ways, message));
    if (came === null) ways.take(comments);
  } finally {
    ways.end(came ?? { status: "sent", count: comments.length, at: ways.now() });
  }
}
