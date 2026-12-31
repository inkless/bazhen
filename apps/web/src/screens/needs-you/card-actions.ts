import type { ListKeyRow } from "../../shell/keys/table.ts";
import type { NeedActions, NeedRow } from "../../subjects/needs-you.ts";

export type Action = NeedRow["actions"][number];

/** An action a row may offer, as its card draws and does it. */
export interface CardAction {
  /** What its button is called. */
  readonly name: string;
  /** The key that does it, by its name in the table; of two with one key, the first offered has it. */
  readonly key?: ListKeyRow["id"];
  /** It settles the request itself, so it isn't there while a reason for it is written. */
  readonly settles?: true;
  /** Asks the daemon for it; none for a reply, which opens the box for the words. */
  readonly run?: (row: NeedRow, to: NeedActions, key: string) => Promise<void>;
}

/** Each action, in the order drawn; the first a row offers is its primary one. */
export const ACTIONS: Readonly<Record<Action, CardAction>> = {
  allow: {
    name: "Allow",
    key: "need.allow",
    settles: true,
    run: ({ id }, to, key) => to.answer(id, "allow", key),
  },
  deny: {
    name: "Deny",
    key: "need.deny",
    settles: true,
    run: ({ id }, to, key) => to.answer(id, "deny", key),
  },
  reply: { name: "Reply" },
  resend: { name: "Send the message again", run: ({ id }, to, key) => to.resend(id, key) },
  dismiss: {
    name: "Dismiss",
    key: "need.deny",
    run: ({ id, source }, to, key) =>
      source === "notice" ? to.dismissNotice(id, key) : to.dismiss(id, key),
  },
};

const isAction = (name: string): name is Action => Object.hasOwn(ACTIONS, name);

export const DRAWN: readonly Action[] = Object.keys(ACTIONS).filter(isAction);
