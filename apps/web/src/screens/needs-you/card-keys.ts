import type { AskedQuestion } from "@bazhen/protocol/web";
import type { KeyboardEvent } from "react";
import { takePartKey } from "../../shell/keys/part-keys.ts";
import { LIST_KEY_TABLE } from "../../shell/keys/table.ts";
import type { Answered, NeedRow } from "../../subjects/needs-you.ts";
import { alone } from "../row-keys.ts";
import { nextOpen, pickedAfter, questionFor } from "./asked-text.ts";

export type Action = NeedRow["actions"][number];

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
  /** Shows the box for the words of the question `at` and goes into it. */
  readonly write: (at: number) => void;
  /** Opens its agent's terminal, where it has one. */
  readonly open: (() => void) | undefined;
  /** Keeps what is picked of the question `at`, drawn at once. */
  readonly pick: (picks: readonly string[], at: number) => void;
  readonly focusCard: () => void;
  readonly focusSend: () => void;
  readonly focusQuestion: (at: number) => void;
}

/** The question a key pressed at `from` is for: the one focus is in, or the first still open. */
function questionAt({ answers }: KeyedCard, from: HTMLElement): number {
  const focused = from.closest<HTMLElement>("[data-question]")?.dataset["question"];
  return questionFor(answers, focused === undefined ? null : Number(focused));
}

/** Picks the answer at a number's place. */
function pickFrom(card: KeyedCard, from: HTMLElement) {
  const { questions, answers } = card;
  const several = questions.length > 1;
  const at = questionAt(card, from);
  const ask = questions[at];
  if (!card.takesWords || card.isPending || ask === undefined) return undefined;
  return (place: number) => {
    const choice = ask.options[place];
    if (choice === undefined) return;
    const next = answers.map((one, other) =>
      other === at ? { ...one, picks: pickedAfter(ask, one.picks, choice.label) } : one,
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
  if (!(target instanceof HTMLElement)) return;
  if (key === "Escape" && alone(event) && isBox(target)) {
    event.preventDefault();
    card.focusCard();
    return;
  }
  const isFree = !card.isPending && !card.isReasoning;
  // On what the reply has of its own, as Send, a letter that answers could be one meant as a word.
  const isInReply = target.closest("[data-reply]") !== null;
  /** Presses the first of `actions` the card offers. */
  const first = (...actions: readonly Action[]) => {
    const offered = isFree && !isInReply ? actions.find(card.offers) : undefined;
    return offered && card.press[offered];
  };
  takePartKey(
    event,
    {
      "list.open": target === currentTarget ? card.open : undefined,
      "need.allow": first("allow"),
      "need.deny": first("deny", "dismiss"),
      "need.reply":
        isFree && card.offers("reply") ? () => card.write(questionAt(card, target)) : undefined,
      "need.pick": pickFrom(card, target),
    },
    LIST_KEY_TABLE,
  );
}
