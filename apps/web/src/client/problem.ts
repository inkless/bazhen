import type { BusyShell, ErrorCode, FieldRefused } from "@bazhen/protocol/web";

/** Why something the app asked of the daemon failed, as a screen tells the person. */
export interface Problem {
  /** The daemon's code for it, or null when no answer carried one, as when the daemon is down. */
  readonly code: ErrorCode | null;
  /** What failed, in plain words. */
  readonly message: string;
  /** Whether asking again could succeed, so the screen offers Retry. */
  readonly retryable: boolean;
  /** The programs a `busy` refusal found running, for the screen to ask before it closes them. */
  readonly busy?: readonly BusyShell[];
  /** What is wrong with each field of the request, where the daemon says it by field. */
  readonly fields?: readonly FieldRefused[];
  /** Of a close that stands, as the daemon recorded it: what finishes it, without why it failed. */
  readonly closing?: string;
}
