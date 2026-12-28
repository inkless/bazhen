import { type AskedQuestion, NeedRow } from "@bazhen/protocol/web";
import type { Client } from "../client/client.ts";

/**
 * How long the words of an item the person dismissed are kept. The daemon lets a dismissal be
 * undone at any time, so this is for one taken back soon after.
 */
export const DISMISSED_MS = 10 * 60_000;

/**
 * What came of the person's own last action on an item: `unsure` where an answer was sent and no
 * word came back, so it may have arrived. A denial with a reason landed, and the agent was `told`
 * the reason, may not have been (`untold`), or the daemon didn't say (`unknown`).
 */
export type Outcome = (typeof OUTCOMES)[number];
const OUTCOMES = ["none", "sent", "unsure", "dismissed", "told", "untold", "unknown"] as const;

/** What a person answers a question with, not sent yet: words of their own, picks, or both. */
export interface Answered {
  readonly text: string;
  /** The labels of the answers picked of those it offers. */
  readonly picks: readonly string[];
}

/** What a question is answered with before the person has: one, so that nothing is drawn again for it. */
export const UNANSWERED: Answered = { text: "", picks: [] };

/** What a person is answering an item's agent, and the item as it was when they began. */
export interface Draft extends Answered {
  readonly row: NeedRow;
  /** What they answer each question after the first with, of an item that asks several. */
  readonly more: readonly Answered[];
  /** Focus is in its box. */
  readonly typing: boolean;
  readonly outcome: Outcome;
  /** Its words are kept in case its box opens again, and its card needn't stay for them. */
  readonly putAway: boolean;
}

/**
 * The words half typed to items that need the person, by the item's id. They are kept for the
 * page's life, or until the daemon refuses this browser, and in the page's memory: no log sees
 * them, and no storage but the tab's own, from when a page that `carry` was asked of goes until the
 * next one starts.
 */
export interface Drafts {
  readonly of: (id: string) => Draft | undefined;
  /**
   * The items whose cards must stay though they close, as someone is typing in their box, or left
   * words in it or an answer picked: the same array until one joins or leaves.
   */
  readonly held: () => readonly NeedRow[];
  /** The person wrote `text` for the item's question `at`, counted from 0, or the only one. */
  readonly write: (row: NeedRow, text: string, at?: number) => void;
  /** The person picked `picks`, and no other, of the answers the question `at` offers. */
  readonly pick: (row: NeedRow, picks: readonly string[], at?: number) => void;
  /** The item changed, as when its agent was renamed: its card is kept as it is now. */
  readonly follow: (row: NeedRow) => void;
  /** Focus came to the item's box. */
  readonly enter: (row: NeedRow) => void;
  /** Focus left the item's box, or the box has gone. */
  readonly leave: (id: string) => void;
  /** `text`, `picks` and `more` have been sent; what was written or picked since stays. */
  readonly land: (
    row: NeedRow,
    text: string,
    picks: readonly string[],
    more?: readonly Answered[],
  ) => void;
  /** A denial with the reason `text` landed: the words stay unless the agent was given them. */
  readonly denied: (row: NeedRow, text: string, given: boolean | undefined) => void;
  /** An answer was sent, and no word of it came back. */
  readonly doubt: (id: string) => void;
  /**
   * The person dismissed the item: its words are put away, and freed after `DISMISSED_MS` unless
   * it is open again by then.
   */
  readonly dismiss: (id: string) => void;
  readonly putAway: (id: string) => void;
  /** The item's box shows, so its words are in hand again. */
  readonly takeUp: (id: string) => void;
  readonly discard: (id: string) => void;
  /** The items open now by the latest word; `all` is false where more are open than `ids`. */
  readonly seeOpen: (ids: readonly string[], all: boolean) => void;
  /**
   * Has the next page of this tab take over the words, as before a reload; false where the tab
   * can't store them, and they would be lost. Those of an item the person dismissed stay behind.
   */
  readonly carry: () => boolean;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** What takes the words from one page of the tab to the next. */
export interface Carrier {
  /** The tab's storage. */
  readonly storage: {
    readonly read: (key: string) => string | null;
    readonly write: (key: string, value: string | null) => void;
  };
  /** Calls `pack` as the page goes. */
  readonly onLeave: (pack: () => void) => void;
}

export const CARRIED_KEY = "bazhen.carriedWords";

const partOf = (value: unknown, name: string): unknown => Reflect.get(Object(value), name);

/** Whether anything was written or picked for any of its questions. */
const isAnswered = ({ text, picks, more }: Draft) =>
  [{ text, picks }, ...more].some((one) => one.text !== "" || one.picks.length > 0);

const holds = (draft: Draft) => draft.typing || (isAnswered(draft) && !draft.putAway);

/** Whether `draft` has something of the person's in it, though its box is closed or put away. */
const isWorthKeeping = (draft: Draft) => holds({ ...draft, typing: false, putAway: false });

/** The labels in `value` that `ask` offers: any other could be no answer of the person's. */
function pickedOf(ask: AskedQuestion | undefined, value: unknown): readonly string[] {
  const picks: readonly unknown[] = Array.isArray(value) ? value : [];
  return (ask?.options ?? []).map(({ label }) => label).filter((label) => picks.includes(label));
}

/** The answers in `value` to `asks`, the questions of an item after its first. */
function moreOf(asks: readonly AskedQuestion[], value: unknown): readonly Answered[] {
  const answers: readonly unknown[] = Array.isArray(value) ? value : [];
  return asks.map((ask, at) => {
    const text = partOf(answers[at], "text");
    return {
      text: typeof text === "string" ? text : "",
      picks: pickedOf(ask, partOf(answers[at], "picks")),
    };
  });
}

/** The draft a page left as `value`, or null where this one can't read it. */
function unpacked(value: unknown): Draft | null {
  const row = NeedRow.safeParse(partOf(value, "row"));
  const text = partOf(value, "text");
  if (!row.success || typeof text !== "string") return null;
  const outcome = OUTCOMES.find((one) => one === partOf(value, "outcome")) ?? "none";
  const putAway = partOf(value, "putAway") === true;
  const { asks = [] } = row.data;
  const picks = pickedOf(asks[0], partOf(value, "picks"));
  const more = moreOf(asks.slice(1), partOf(value, "more"));
  const draft = { row: row.data, text, picks, more, typing: false, outcome, putAway };
  return isWorthKeeping(draft) ? draft : null;
}

/** Takes what the page before left in `storage`, which keeps none of it. */
function takeCarried(storage: Carrier["storage"]): readonly Draft[] {
  const left = storage.read(CARRIED_KEY);
  if (left === null) return [];
  storage.write(CARRIED_KEY, null);
  try {
    const values: unknown = JSON.parse(left);
    return Array.isArray(values) ? values.flatMap((value) => unpacked(value) ?? []) : [];
  } catch {
    return [];
  }
}

/** One for the whole page, so words outlive the screen they were typed on. */
export function createDrafts(
  client: Pick<Client, "onUnpaired">,
  later: (run: () => void, ms: number) => void,
  { storage, onLeave }: Carrier,
): Drafts {
  const drafts = new Map(takeCarried(storage).map((draft) => [draft.row.id, draft]));
  /** The latest dismissal of each item whose words are kept for its undo. */
  const dismissals = new Map<string, object>();
  const wakes = new Set<() => void>();
  let held: readonly NeedRow[] = [];
  const settle = () => {
    const now = [...drafts.values()].filter(holds).map(({ row }) => row);
    const same = now.length === held.length && now.every((row, at) => row === held[at]);
    if (!same) held = now;
    for (const wake of wakes) wake();
  };
  const change = (row: NeedRow, part: Partial<Draft>) => {
    const was = drafts.get(row.id) ?? {
      row,
      ...UNANSWERED,
      more: [],
      typing: false,
      outcome: "none",
      putAway: false,
    };
    const next = { ...was, ...part };
    if (next.typing || isAnswered(next)) drafts.set(row.id, next);
    else drafts.delete(row.id);
    settle();
  };
  const changeKept = (id: string, part: Partial<Draft>) => {
    const was = drafts.get(id);
    if (was !== undefined) change(was.row, part);
  };
  /** `row`'s question `at`, answered with `part` in place of what it had. */
  const answer = (row: NeedRow, at: number, part: Partial<Answered>) => {
    if (at === 0) {
      change(row, { row, ...part, putAway: false });
      return;
    }
    const was = drafts.get(row.id)?.more ?? [];
    const count = Math.max(was.length, at);
    const more = Array.from({ length: count }, (_, place) => {
      const one = was[place] ?? UNANSWERED;
      return place === at - 1 ? { ...one, ...part } : one;
    });
    change(row, { row, more, putAway: false });
  };
  const landed = (
    row: NeedRow,
    sent: Answered,
    outcome: Outcome,
    more: readonly Answered[] = [],
  ) => {
    const now = drafts.get(row.id);
    const since = (is: Answered, was: Answered | undefined): Answered => ({
      text: is.text === was?.text ? "" : is.text,
      picks: is.picks === was?.picks ? [] : is.picks,
    });
    change(row, {
      outcome,
      ...(now !== undefined && since(now, sent)),
      ...(now !== undefined && { more: now.more.map((one, at) => since(one, more[at])) }),
    });
  };
  let open: { readonly ids: readonly string[]; readonly all: boolean } = { ids: [], all: true };
  const free = (id: string, dismissal: object) => {
    if (dismissals.get(id) !== dismissal) return;
    if (open.ids.includes(id)) {
      dismissals.delete(id);
      return;
    }
    const draft = drafts.get(id);
    if (draft?.typing === true || !open.all) {
      later(() => free(id, dismissal), DISMISSED_MS);
      return;
    }
    dismissals.delete(id);
    if (draft?.putAway === true && drafts.delete(id)) settle();
  };
  /** The words as the next page takes them, or null for none. */
  const packed = () => {
    const words = [...drafts.values()].filter(
      (draft) => draft.outcome !== "dismissed" && isWorthKeeping(draft),
    );
    return words.length === 0 ? null : JSON.stringify(words);
  };
  let isCarrying = false;
  onLeave(() => {
    if (isCarrying) storage.write(CARRIED_KEY, packed());
  });
  settle();
  client.onUnpaired((why) => {
    // Only a browser that was cut off gives them up: one that lost its key pairs again and goes on.
    if (why !== "removed") return;
    drafts.clear();
    dismissals.clear();
    settle();
  });
  return {
    of: (id) => drafts.get(id),
    held: () => held,
    write: (row, text, at = 0) => answer(row, at, { text }),
    pick: (row, picks, at = 0) => answer(row, at, { picks }),
    enter: (row) => change(row, { row, typing: true, putAway: false }),
    follow(row) {
      const was = drafts.get(row.id);
      if (was !== undefined && was.row !== row) change(row, { row });
    },
    leave(id) {
      if (drafts.get(id)?.typing === true) changeKept(id, { typing: false });
    },
    land: (row, text, picks, more) => landed(row, { text, picks }, "sent", more),
    denied(row, text, given) {
      if (given === true) landed(row, { ...UNANSWERED, text }, "told");
      else change(row, { outcome: given === false ? "untold" : "unknown" });
    },
    doubt: (id) => changeKept(id, { outcome: "unsure" }),
    dismiss(id) {
      if (!drafts.has(id)) return;
      const dismissal = {};
      dismissals.set(id, dismissal);
      later(() => free(id, dismissal), DISMISSED_MS);
      changeKept(id, { outcome: "dismissed", putAway: true });
    },
    putAway: (id) => changeKept(id, { putAway: true }),
    takeUp(id) {
      dismissals.delete(id);
      const was = drafts.get(id);
      if (was?.putAway !== true) return;
      const outcome = was.outcome === "dismissed" ? "none" : was.outcome;
      changeKept(id, { outcome, putAway: false });
    },
    discard(id) {
      if (drafts.delete(id)) settle();
    },
    seeOpen(ids, all) {
      open = { ids, all };
    },
    carry() {
      const words = packed();
      // Only to see that they fit: they are stored as the page goes, which it may yet not do.
      storage.write(CARRIED_KEY, words);
      isCarrying = storage.read(CARRIED_KEY) === words;
      storage.write(CARRIED_KEY, null);
      return isCarrying;
    },
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
