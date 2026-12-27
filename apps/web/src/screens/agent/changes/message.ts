import type { Quoted } from "../../../subjects/comments.ts";
import { linesWord } from "./diff-lines.ts";

/** The most a message may be, as the daemon's mailbox counts it, for either agent. */
export const MOST_SENT = 20_000;

/** A comment as it is sent. */
export interface Sent {
  /** Its lines as they are numbered now, or as they were once they are gone. */
  readonly lines: Pick<Quoted, "first" | "last">;
  readonly at: Pick<Quoted, "path" | "quote">;
  readonly text: string;
  /** Its repository's name, or null where the agent has only one. */
  readonly repository: string | null;
}

/** What the agent is asked, and apart from it the comments. */
export interface Message {
  readonly first: string;
  readonly rest: string;
}

/** What draws as nothing or acts on a terminal, but for a line's end and a tab. */
const UNSEEN = /(?![\n\t])[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}]/gu;

/**
 * `text` with what can't be seen in it spelled out, so that the agent is told what the person saw
 * and nothing more.
 */
const shown = (text: string) =>
  text.replaceAll(UNSEEN, (one) => `\\u{${(one.codePointAt(0) ?? 0).toString(16)}}`);

/** A fence longer than any in `quote`, so that none of its lines ends it. */
function fenceFor(quote: readonly string[]): string {
  const runs = quote.flatMap((line) => line.match(/`+/g) ?? []);
  return "`".repeat(Math.max(3, ...runs.map((run) => run.length + 1)));
}

function said({ lines, at: { path, quote }, text, repository }: Sent): string {
  const fence = fenceFor(quote);
  const place = `${repository === null ? "" : `${repository}: `}${path}, ${linesWord(lines)}`;
  return [
    place,
    `${fence}diff`,
    ...quote.map((line) => line.replace(/\r$/, "")),
    fence,
    text.trim(),
  ]
    .map(shown)
    .join("\n");
}

/** Every comment as one message, in the order they were written. */
export const messageOf = (comments: readonly Sent[]): Message => ({
  first: "Please act on my comments on your changes.",
  rest: comments.map(said).join("\n\n"),
});

export const wholeOf = ({ first, rest }: Message): string => `${first}\n\n${rest}`;
