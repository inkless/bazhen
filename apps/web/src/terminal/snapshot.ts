import { HISTORY_LINES, HOLDER_MAX_HISTORY_LINES, MAX_ROWS } from "@bazhen/protocol/web";

/**
 * The scrollback that keeps `historyLines` of history. A terminal that shrinks pushes the rows it
 * loses into its scrollback, so there is a screen's room beyond them. A daemon that doesn't say
 * keeps `HISTORY_LINES`; one that asks for more than any terminal can keep gets the most one can,
 * so a bad frame can't make the page hold unbounded memory.
 */
export const scrollbackFor = (historyLines: number | null): number =>
  Math.min(historyLines ?? HISTORY_LINES, HOLDER_MAX_HISTORY_LINES) + MAX_ROWS;

/** What a view's terminal needs to start over for a snapshot. */
export interface SnapshotTarget {
  readonly options: { scrollback?: number };
  reset(): void;
}

/**
 * Readies a terminal for a snapshot: its scrollback sized first, or the history past the old depth
 * would be lost as it is written, then cleared.
 */
export function startSnapshot(term: SnapshotTarget, historyLines: number | null): void {
  term.options.scrollback = scrollbackFor(historyLines);
  term.reset();
}
