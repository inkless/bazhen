import type { ListKeyRow } from "../../shell/keys/table.ts";

/** What a card leaves to the place it stands in. All else of it is the same in each. */
export interface CardPlace {
  /** The keys the card answers there, which its buttons show. */
  readonly takes: (key: ListKeyRow["id"]) => boolean;
  /** Whether it says whose it is and leads to that agent's terminal. */
  readonly saysAgent: boolean;
}

/** In the list of Needs you, which a cursor goes through. */
export const IN_LIST: CardPlace = { takes: () => true, saysAgent: true };

/**
 * Beside its agent's terminal, which has the cursor: a letter meant for that answers nothing. The key
 * that sends alone is the card's, from its box, its answers and the card itself.
 */
export const AT_AGENT: CardPlace = { takes: (key) => key === "answer.send", saysAgent: false };
