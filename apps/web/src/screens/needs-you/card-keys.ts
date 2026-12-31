import type { PartKeys, Stop } from "../../shell/keys/part.ts";
import type { ListKeyRow } from "../../shell/keys/table.ts";
import { answerKeys, nextStop } from "./answer-keys.ts";
import { isAnswer, questionFor } from "./asked-text.ts";
import { ACTIONS, type Action, DRAWN } from "./card-actions.ts";
import { CARD, LINK, PAGE, askedAt } from "./card-stops.ts";
import type { NeedCard } from "./use-need-card.tsx";

/** The stops of the reply itself, where a letter that answers could be one meant as a word. */
const IN_REPLY: ReadonlySet<Stop> = new Set(["send", "cancel", "copy", "discard"]);

/** The action each key that has one does on a card: the first it offers of those with that key. */
export function keyedActions({ offers }: Pick<NeedCard, "offers">) {
  const keyed = new Map<ListKeyRow["id"], Action>();
  for (const action of DRAWN) {
    const { key } = ACTIONS[action];
    if (key !== undefined && offers(action) && !keyed.has(key)) keyed.set(key, action);
  }
  return keyed;
}

/** What each key does now on `card`, with focus on `stop`. */
export function cardKeys(card: NeedCard, stop: Stop): PartKeys<ListKeyRow["id"]> {
  const { answers, goTo, pending, several, takesWords } = card;
  const asked = { ...card, canAnswer: takesWords && !pending };
  const on = askedAt(stop);
  const canDecide = !pending && !card.reasoning && !IN_REPLY.has(stop);
  const actions = canDecide ? keyedActions(card) : new Map<ListKeyRow["id"], Action>();
  const decide = (action: Action) => {
    // The button focus was on is disabled meanwhile, and not every browser says that focus left it.
    goTo(action);
    card.press(action);
  };
  const pressed = Object.fromEntries(
    [...actions].map(([key, action]) => [key, () => decide(action)]),
  );
  const allow = actions.get("need.allow");

  const send = () => {
    // From another button it does nothing, nor sends a reason out of its sight.
    if (stop !== CARD && stop !== "send" && on === null) return;
    if (card.canSend && (!card.denies || on !== null)) {
      // A card that closes with focus in its box keeps it, for what is still being typed.
      if (on !== null) goTo("send");
      card.send();
    } else if (several && asked.canAnswer && !answers.every(isAnswer))
      goTo(nextStop(asked, answers, questionFor(answers, on?.at ?? null)));
  };
  const fromCard = () => {
    if (card.isUnread()) card.readOn(1);
    else if (card.begin === PAGE) goTo(PAGE);
    // To a button that answers it doesn't go by itself: Enter pressed on would press that.
    else if (card.begin === CARD && asked.canAnswer) card.write(questionFor(answers, null));
  };
  return {
    ...pressed,
    ...answerKeys(asked, stop),
    ...(stop === CARD && { "cursor.take": fromCard }),
    // Nobody allows what they haven't seen: the first A goes to the end of a card that long.
    ...(allow !== undefined && card.isUnread(allow) && { "need.allow": () => void goTo(allow) }),
    // On a link it opens a tab of its own.
    "answer.send": stop === LINK ? undefined : send,
    "need.terminal": card.open,
    // An answer has Space for itself, as a box to tick does.
    "need.page": on === null ? (at) => card.readOn(at === 0 ? 1 : -1) : undefined,
  };
}
