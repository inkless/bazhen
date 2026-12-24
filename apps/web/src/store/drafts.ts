import type { NeedRow } from "@bazhen/protocol/web";

/** The words a person is writing to an item's agent, and the item as it was when they began. */
export interface Draft {
  readonly row: NeedRow;
  readonly text: string;
  /** Focus is in its box. */
  readonly typing: boolean;
  /** An answer of the person's to this item has gone. */
  readonly sent: boolean;
  /** Its words are kept in case its box opens again, and its card needn't stay for them. */
  readonly putAway: boolean;
}

/**
 * The words half typed to items that need the person, by the item's id. They are kept for the
 * page's life and in its memory alone: no storage and no log sees them.
 */
export interface Drafts {
  readonly of: (id: string) => Draft | undefined;
  /**
   * The items whose cards must stay though they close, as someone is typing in their box or left
   * words in it: the same array until one joins or leaves.
   */
  readonly held: () => readonly NeedRow[];
  readonly write: (row: NeedRow, text: string) => void;
  /** Focus came to the item's box. */
  readonly enter: (row: NeedRow) => void;
  /** Focus left the item's box, or the box has gone. */
  readonly leave: (id: string) => void;
  /** `text` has been sent; words written since stay. */
  readonly land: (row: NeedRow, text: string) => void;
  readonly putAway: (id: string) => void;
  /** The item's box shows, so its words are in hand again. */
  readonly takeUp: (id: string) => void;
  readonly discard: (id: string) => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

const holds = ({ typing, text, putAway }: Draft) => typing || (text !== "" && !putAway);

/** One for the whole page, so words outlive the screen they were typed on. */
export function createDrafts(): Drafts {
  const drafts = new Map<string, Draft>();
  const wakes = new Set<() => void>();
  let held: readonly NeedRow[] = [];
  const settle = () => {
    const now = [...drafts.values()].filter(holds).map(({ row }) => row);
    const same = now.length === held.length && now.every(({ id }, at) => id === held[at]?.id);
    if (!same) held = now;
    for (const wake of wakes) wake();
  };
  const change = (row: NeedRow, part: Partial<Draft>) => {
    const was = drafts.get(row.id) ?? { row, text: "", typing: false, sent: false, putAway: false };
    const next = { ...was, ...part };
    if (next.typing || next.text !== "") drafts.set(row.id, next);
    else drafts.delete(row.id);
    settle();
  };
  const changeKept = (id: string, part: Partial<Draft>) => {
    const was = drafts.get(id);
    if (was !== undefined) change(was.row, part);
  };
  return {
    of: (id) => drafts.get(id),
    held: () => held,
    write: (row, text) => change(row, { row, text, putAway: false }),
    enter: (row) => change(row, { row, typing: true, putAway: false }),
    leave: (id) => changeKept(id, { typing: false }),
    land: (row, text) =>
      change(row, { sent: true, ...(drafts.get(row.id)?.text === text && { text: "" }) }),
    putAway: (id) => changeKept(id, { putAway: true }),
    takeUp(id) {
      if (drafts.get(id)?.putAway === true) changeKept(id, { putAway: false });
    },
    discard(id) {
      if (drafts.delete(id)) settle();
    },
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
