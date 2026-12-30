import { PageDecisions } from "@bazhen/protocol/web";
import { type Read, useReread } from "./task-files.ts";

/** What a page asks the person to decide. */
export type Asks = {
  readonly read: Read<PageDecisions>;
  /** When what was read last came to be so here, in milliseconds. */
  readonly readAt: number;
  readonly readAgain: () => void;
};

/** Whether `text`, a web page's, may ask for a decision: the daemon alone reads what it is. */
export const mayAsk = (text: string): boolean => /data-(?:decision|option)/i.test(text);

/** What the page at `address`, a file's in its folder's list, asks, read every so often while wanted. */
export function usePageDecisions(address: string, isWanted: boolean): Asks {
  const from = `/v1/notebook-decisions/${address}`;
  const { held, readAgain } = useReread(from, PageDecisions, { isWanted });
  const read = held.from === from && isWanted ? held.read : ({ status: "reading" } as const);
  return { read, readAt: held.at, readAgain };
}
