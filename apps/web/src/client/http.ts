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
    const { error, message, busy, fields } = said.data;
    return {
      code: error,
      message,
      retryable: RETRYABLE.has(error),
      ...(busy === undefined ? {} : { busy }),
      ...(fields === undefined ? {} : { fields }),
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

/** What a file holds, or why it isn't given: it is larger than was asked for, or is neither. */
export type FileContent =
  | { readonly is: "text"; readonly text: string }
  /** A picture, its type the one its first bytes say. */
  | { readonly is: "picture"; readonly blob: Blob }
  | { readonly is: "too-large" }
  | { readonly is: "neither" };

/** The most bytes that are read of a file that is text, and of one that is a picture. */
export interface Most {
  readonly text: number;
  readonly picture: number;
}

/** How each kind of picture that is shown starts, a dot for any one character. */
const PICTURES = [
  ["image/png", /^\x89PNG\r\n.\n/],
  ["image/jpeg", /^\xff\xd8\xff/],
  ["image/gif", /^GIF8[79]a/],
  ["image/webp", /^RIFF.{4}WEBP/s],
] as const;
/** How many bytes tell which it is. */
const HEAD = 12;

/** The type of the picture that starts as `parts` do, or null: a file's name says nothing of it. */
function pictureType(parts: readonly Uint8Array[]): string | null {
  const head = parts.flatMap((part) => [...part.subarray(0, HEAD)]).slice(0, HEAD);
  const start = String.fromCharCode(...head);
  return PICTURES.find(([, starts]) => starts.test(start))?.[0] ?? null;
}

/**
 * The body of `res`, once all of it is in, and no more of it than `most` says: a file may have
 * grown since its size was read. Only UTF-8 with no NUL in it is text.
 */
export async function readFile(res: Response, most: Most): Promise<FileContent> {
  const reader = res.body?.getReader();
  const parts: Uint8Array<ArrayBuffer>[] = [];
  let bytes = 0;
  for (;;) {
    const next = await reader?.read();
    if (next === undefined || next.done) break;
    bytes += next.value.byteLength;
    parts.push(next.value);
    if (bytes > most.text && (bytes > most.picture || pictureType(parts) === null)) {
      await reader?.cancel();
      return { is: "too-large" };
    }
  }
  const type = pictureType(parts);
  return type === null ? textIn(parts) : { is: "picture", blob: new Blob(parts, { type }) };
}

/** The text `parts` are, if they are. */
function textIn(parts: readonly Uint8Array[]): FileContent {
  const decoder = new TextDecoder("utf-8", { fatal: true });
  try {
    const text = parts.map((part) => decoder.decode(part, { stream: true })).join("");
    const whole = text + decoder.decode();
    return whole.includes("\0") ? { is: "neither" } : { is: "text", text: whole };
  } catch {
    return { is: "neither" };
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
