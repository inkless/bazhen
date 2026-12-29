import { type Marks, type Picked, NO_DECISION } from "./marks.ts";

/** What a page shows of the answers to it. */
export interface Shown {
  /** What is answered, by the number of its decision. */
  readonly picks: ReadonlyMap<number, Picked>;
  /** The decision at hand. */
  readonly hand: Hand | null;
}

/** A decision at hand; another object each time the person goes to one. */
export type Hand = {
  readonly number: number;
  /** Whether the page goes to it. */
  readonly goes: boolean;
};

export const NOTHING_SHOWN: Shown = { picks: new Map(), hand: null };

/**
 * The places to send a page to, in this order, that shows `was` and is to show `now`. One that shows
 * an answer has its decision at hand too, so the decision at hand comes last.
 */
export function placesTo(
  was: Shown,
  now: Shown,
  { placeOf, handAt }: Pick<Marks, "placeOf" | "handAt">,
): readonly string[] {
  const { picks, hand } = now;
  const numbers = [...new Set([...was.picks.keys(), ...picks.keys()])];
  const others = numbers.filter((one) => was.picks.get(one) !== picks.get(one));
  const isAnswered = hand !== null && others.includes(hand.number);
  const changed = isAnswered
    ? [...others.filter((one) => one !== hand.number), hand.number]
    : others;
  const places = changed.map((one) => placeOf(one, picks.get(one) ?? null));
  // With none at hand, a place that is no decision's: else the one shown last looked so.
  if (hand === null) return places.length === 0 ? places : [...places, handAt(NO_DECISION, false)];
  const goes = hand.goes && was.hand !== hand;
  const isThere = isAnswered || (was.hand?.number === hand.number && places.length === 0);
  return isThere && !goes ? places : [...places, handAt(hand.number, goes)];
}
