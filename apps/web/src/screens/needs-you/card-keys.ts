import type { AskedQuestion } from "@bazhen/protocol/web";
import type { KeyboardEvent } from "react";
import { typesText } from "../../shell/keys/match.ts";
import type { Answered, NeedRow } from "../../subjects/needs-you.ts";
import { alone } from "../row-keys.ts";
import { isSendKey } from "../send-key.ts";
import { nextOpen, pickedAfter, questionFor } from "./asked-text.ts";

export type Action = NeedRow["actions"][number];

/** The action each key takes on the row focus is on or in: the first of its own the row offers. */
const KEYS: Readonly<Record<string, readonly Action[]>> = {
  a: ["allow"],
  d: ["deny", "dismiss"],
  r: ["reply"],
};

/** The keys that pick an answer of those a question offers, in their order. */
const PICKS: readonly string[] = ["1", "2", "3", "4"];

const ROW_KEYS: ReadonlySet<string> = new Set([...Object.keys(KEYS), ...PICKS]);

/** Whether a key acts on the row focus is on or in. */
export const actsOnRow = (event: KeyboardEvent) => ROW_KEYS.has(event.key) || isSendKey(event);

/** Whether `element` is a box for the person's words: a card has no other text fields. */
export const isBox = (element: EventTarget | null) => element instanceof HTMLTextAreaElement;

/** A card as its keys find it. */
export interface KeyedCard {
  readonly questions: readonly AskedQuestion[];
  readonly answers: readonly Answered[];
  /** An answer can be picked and written now. */
  readonly takesWords: boolean;
  /** What was last done is still under way. */
  readonly isPending: boolean;
  /** The box for a denial's reason shows, whose own button alone answers. */
  readonly isReasoning: boolean;
  readonly offers: (action: Action) => boolean;
  readonly press: Readonly<Record<Action, () => void>>;
  /** Opens its agent's terminal, where it has one. */
  readonly open: (() => void) | undefined;
  /** Keeps what is picked of the question `at`, drawn at once. */
  readonly pick: (picks: readonly string[], at: number) => void;
  readonly focusCard: () => void;
  readonly focusSend: () => void;
  readonly focusQuestion: (at: number) => void;
}

/** Picks the answer the key at `key` of `PICKS` stands for, if there is one to pick now. */
function pickBy(card: KeyedCard, key: number, from: HTMLElement): (() => void) | undefined {
  const { questions, answers } = card;
  const several = questions.length > 1;
  const focused = from.closest<HTMLElement>("[data-question]")?.dataset["question"];
  const at = questionFor(answers, focused === undefined ? null : Number(focused));
  const ask = questions[at];
  const choice = ask?.options[key];
  if (!card.takesWords || ask === undefined || choice === undefined) return undefined;
  return () => {
    const next = answers.map((one, place) =>
      place === at ? { ...one, picks: pickedAfter(ask, one.picks, choice.label) } : one,
    );
    card.pick(next[at]?.picks ?? [], at);
    const following = nextOpen(next, at);
    const goesOn = next[at]?.picks.length !== 0 && !(several && ask.many);
    if (several && !goesOn) card.focusQuestion(at);
    else if (following === null) card.focusSend();
    else if (several) card.focusQuestion(following);
    else card.focusCard();
  };
}

/** Does what the key of `event`, pressed on `card` or in it, is for there. */
export function pressOnCard(event: KeyboardEvent, card: KeyedCard): void {
  const { key, target, currentTarget } = event;
  if (!alone(event) || !(target instanceof HTMLElement)) return;
  if (key === "Escape" && isBox(target)) {
    event.preventDefault();
    card.focusCard();
    return;
  }
  if (typesText(target)) return;
  if (key === "Enter" && target === currentTarget && card.open !== undefined) {
    event.preventDefault();
    // Held on from what sent the answer of the row before, it would go on into the terminal.
    if (!event.repeat) card.open();
    return;
  }
  const pick = pickBy(card, PICKS.indexOf(key), target);
  if (pick !== undefined) {
    if (event.repeat || card.isPending) return;
    event.preventDefault();
    pick();
    return;
  }
  const action = Object.hasOwn(KEYS, key) ? KEYS[key]?.find(card.offers) : undefined;
  if (action === undefined || event.repeat || card.isPending || card.isReasoning) return;
  if (target.closest("[data-reply]") !== null) return;
  event.preventDefault();
  card.press[action]();
}
