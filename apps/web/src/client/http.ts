import { type ErrorCode, ErrorResponse, parseJson } from "@bazhen/protocol/web";
import type { Problem } from "./problem.ts";

/** What reads a response's body: a zod schema, or anything that parses as one does. */
export interface Schema<T> {
  parse(data: unknown): T;
}

/** A request that failed, carrying the problem to show. */
export class ProblemError extends Error {
  readonly problem: Problem;

  constructor(problem: Problem) {
    super(problem.message);
    this.name = "ProblemError";
    this.problem = problem;
  }
}

/**
 * The daemon's codes that a later try of the same request may get past. A `busy` or
 * `server_unconfirmed` refusal comes back the same until the person says to go on, which asks
 * another request.
 */
export const RETRYABLE: ReadonlySet<ErrorCode> = new Set<ErrorCode>([
  "unavailable",
  "rate_limited",
]);

/** What the daemon said when it refused, in its own words, or the status when it said nothing. */
export function refusal(status: number, text: string): Problem {
  const said = ErrorResponse.safeParse(parseJson(text));
  if (said.success) {
    const { error, message, busy } = said.data;
    return {
      code: error,
      message,
      retryable: RETRYABLE.has(error),
      ...(busy === undefined ? {} : { busy }),
    };
  }
  return {
    code: null,
    message: `the daemon refused the request (${status})`,
    retryable: status >= 500 || status === 429,
  };
}

/** What a read says once the daemon has gone on asking for it later. */
export const TOO_BUSY = "Bazhen is too busy to answer right now.";

/**
 * How long the daemon says to wait before a read is asked again; null where it doesn't say, as
 * asking again then gets the same answer: a harness that fails, or a store that can't be read.
 */
export function againInMs(res: Response): number | null {
  const seconds = Number.parseInt(res.headers.get("retry-after") ?? "", 10);
  return res.status === 503 && seconds >= 0 ? seconds * 1000 : null;
}

/**
 * Why a read failed. The daemon says when to ask again when it couldn't tell in time who asks,
 * which says nothing to a person; any other refusal keeps its words, as one says to restart it.
 */
export function readRefusal(res: Response, text: string): Problem {
  const problem = refusal(res.status, text);
  return againInMs(res) === null ? problem : { ...problem, message: TOO_BUSY };
}

/** The daemon couldn't be reached at all. */
export const UNREACHABLE: Problem = {
  code: null,
  message: "couldn't reach the daemon",
  retryable: true,
};

/** The daemon answered, but in a form this page can't read: another build, most likely. */
export const UNREADABLE: Problem = {
  code: null,
  message: "the daemon answered in a form this page can't read",
  retryable: false,
};

/** A file's text, or why it isn't given: it is larger than was asked for, or it isn't text. */
export type FileText =
  | { readonly is: "text"; readonly text: string }
  | { readonly is: "too-large" }
  | { readonly is: "not-text" };

/**
 * The body of `res` as text, once all of it is in, and no more of it than `most` bytes: a file may
 * have grown since its size was read. Only UTF-8 with no NUL in it is text.
 */
export async function readText(res: Response, most: number): Promise<FileText> {
  const decoder = new TextDecoder("utf-8", { fatal: true });
  const reader = res.body?.getReader();
  const parts: Uint8Array[] = [];
  let bytes = 0;
  for (;;) {
    const next = await reader?.read();
    if (next === undefined || next.done) break;
    bytes += next.value.byteLength;
    if (bytes > most) {
      await reader?.cancel();
      return { is: "too-large" };
    }
    parts.push(next.value);
  }
  try {
    const text = parts.map((part) => decoder.decode(part, { stream: true })).join("");
    const whole = text + decoder.decode();
    return whole.includes("\0") ? { is: "not-text" } : { is: "text", text: whole };
  } catch {
    return { is: "not-text" };
  }
}

/** `text` of a successful response, read by `schema`; throws a ProblemError when it can't be. */
export function readBody<T>(text: string, schema: Schema<T>): T {
  try {
    return schema.parse(parseJson(text));
  } catch {
    throw new ProblemError(UNREADABLE);
  }
}
