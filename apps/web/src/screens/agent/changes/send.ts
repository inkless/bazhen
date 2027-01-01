import type { Comment } from "../../../subjects/comments.ts";
import type { Send } from "../../../subjects/sends.ts";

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
  readonly whyNot: (error: unknown) => string;
  readonly now: () => number;
}

/**
 * Sends `comments` as `body`, and takes them out only once they are known to have arrived. It never
 * tries again by itself: what may have arrived would arrive twice.
 */
export async function sendComments(
  ways: Ways,
  body: string,
  comments: readonly Comment[],
): Promise<void> {
  const last = ways.last();
  if (!ways.begin()) return;
  const key = last?.status === "refused" && last.body === body ? last.key : ways.newKey();
  try {
    await ways.post(body, key);
  } catch (error) {
    ways.end({ status: "refused", why: ways.whyNot(error), key, body });
    return;
  }
  ways.take(comments);
  ways.end({ status: "sent", count: comments.length, at: ways.now() });
}
