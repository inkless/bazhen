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
 * Why a read failed. The daemon gives `retry-after` when it couldn't tell in time who asks, which
 * says nothing to a person; any other refusal keeps its words, as one says to restart the daemon.
 */
export function readRefusal(res: Response, text: string): Problem {
  const problem = refusal(res.status, text);
  const isLater = res.status === 503 && res.headers.has("retry-after");
  return isLater ? { ...problem, message: TOO_BUSY } : problem;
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

/** `text` of a successful response, read by `schema`; throws a ProblemError when it can't be. */
export function readBody<T>(text: string, schema: Schema<T>): T {
  try {
    return schema.parse(parseJson(text));
  } catch {
    throw new ProblemError(UNREADABLE);
  }
}
