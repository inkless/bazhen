import type { ComputerRow, TurnedAwayRow } from "../../subjects/computers.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { messageOf } from "./program-words.ts";

type Held = NonNullable<ComputerRow["held"]>;

const HELD: Readonly<Record<Held, (name: string) => string>> = {
  connecting: () => "Connecting…",
  unreachable: () => "Can't be reached. It may be off or asleep.",
  not_running: (name) => `Bazhen isn't running on ${name}.`,
  no_bazhen: (name) => `No Bazhen was found on ${name}. Install it there.`,
  no_ssh: () => "This computer has no ssh to connect with.",
  not_let_in: () => "ssh can't log in: none of your keys is let in there.",
  host_unknown: () => "ssh can't log in: it doesn't know that computer's key, or the key changed.",
  older_here: () => "Its Bazhen is newer: update the one here.",
  older_there: () => "Its Bazhen is older: update it there.",
  another_computer: () => "Another Bazhen answers there now.",
  name_taken: () => "This computer's name is taken there, by that one or another.",
  refused: () => "The Bazhen there doesn't take the connection.",
};

/** What to call a computer: its name, else its host's. */
export const nameOf = ({ name, host }: Pick<ComputerRow, "name" | "host">) =>
  name ?? host ?? "A computer with no name";

/** How messages stand with a computer the page calls `name`; null where there is nothing to say. */
export function standingOf(row: ComputerRow, name: string): string | null {
  const { state, ssh, held } = row;
  if (ssh === null) {
    return state === "connected"
      ? `Turned on at ${name}. Turn it off there.`
      : `Turned on at ${name}, which isn't connected now.`;
  }
  if (state === "connected") return null;
  if (state === "connecting") return "Connecting…";
  return held === null ? "Not connected." : HELD[held](name);
}

/** Whether pressing Try again can help. */
export const mayRetry = ({ state, ssh, held }: ComputerRow): boolean =>
  state === "away" && ssh !== null && held !== "connecting";

/** What agents write to a computer as; null where it is what the page calls it, in small letters. */
export function writtenAs(row: ComputerRow, name: string): string | null {
  const address = row.called ?? row.name;
  return row.state !== "connected" || address === name.toLowerCase() ? null : address;
}

/** Whether ssh said that the program that holds the key didn't let it be used. */
export const keyRefused = ({ said }: Pick<ComputerRow, "said">): boolean =>
  said?.endsWith("agent refused operation") === true;

export const waitingOf = (count: number) =>
  count === 1 ? "1 message waits for it." : `${count} messages wait for it.`;

/** What becomes of the `count` messages that wait for a computer that is let go. */
export const givenUp = (count: number) =>
  count === 1
    ? "The message that waits for it is given up, and its sender is told."
    : `The ${count} messages that wait for it are given up, and their senders are told.`;

/** Why one that connected by itself wasn't let in, and what the person can do about it. */
export const TURNED_AWAY: Readonly<Record<TurnedAwayRow["why"], string>> = {
  name_taken:
    "Its name is taken here, by this computer or another. Turn that other one off if it is gone, else give one of the two another name in its Settings, under Computers.",
  no_name: "It has no name agents can write to. Give it one in its Settings, under Computers.",
};

/** Whether the daemon refused what was asked; a lost answer has no code of its own. */
const isRefused = (error: unknown) => typeof refusalOf(error).code === "string";

/** Why a press did nothing, or that nobody knows. */
export const notDone = (error: unknown): string =>
  `${isRefused(error) ? "Nothing was changed" : "It isn't known whether that worked"}: ${messageOf(error)}`;

/** Why agents don't write to a computer by the `name` the person gave it, or that nobody knows. */
export const notCalled = (name: string, error: unknown): string =>
  `${isRefused(error) ? "Agents can't" : "It isn't known whether agents can"} write to it as ${name}: ${messageOf(error)}`;
