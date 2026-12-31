import type { Stop } from "../../shell/keys/part.ts";

/** Focus on the card itself, and on a link in it: neither has a mark that names it. */
export const CARD = "card";
export const LINK = "link";

/** The button that opens the page a card asks about, whose decisions may come after the card does. */
export const PAGE = "page";

/** The stop of the answer at `place` of the question `at`, both from 0. */
export const answerStop = (at: number, place: number) => `answer-${at}-${place}`;

/** The stop of the box for the person's own words on the question `at`. */
export const boxStop = (at: number) => `box-${at}`;

/** The question a stop is in, and which of its answers it is: none for its box. */
export function askedAt(stop: Stop): { at: number; place: number | undefined } | null {
  const [, at, place] =
    /^(?:answer-(\d+)-(\d+)|box-(\d+))$/.exec(stop ?? "")?.filter(Boolean) ?? [];
  if (at === undefined) return null;
  return { at: Number(at), place: place === undefined ? undefined : Number(place) };
}

/** Whether `element` is a box for the person's words: a card has no other text fields. */
export const isBox = (element: EventTarget | null) => element instanceof HTMLTextAreaElement;
