import type { ComputerRow, TurnedAwayRow } from "../../subjects/computers.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { messageOf } from "./program-words.ts";

type Held = NonNullable<ComputerRow["held"]>;

const HELD: Readonly<Record<Exclude<Held, "another_computer">, (name: string) => string>> = {
  connecting: () => "Connecting…",
  unreachable: () => "Can't be reached. It may be off or asleep.",
  not_running: (name) => `Bazhen isn't running on ${name}.`,
  no_bazhen: (name) => `No Bazhen was found on ${name}. Install it there.`,
  no_ssh: () => "This computer has no ssh to connect with.",
  not_let_in: () => "ssh can't log in: none of your keys is let in there.",
  host_unknown: () => "ssh can't log in: it doesn't know that computer's key, or the key changed.",
  older_here: () => "Its Bazhen is newer: update the one here.",
  older_there: () => "Its Bazhen is older: update it there.",
  name_taken: () => "This computer's name is taken there, by that one or another.",
  refused: () => "The Bazhen there doesn't take the connection.",
  not_connected: () => "Not connected: its entry in config.toml changed.",
};

/** What to call a computer: its name, else its host's. */
export const nameOf = ({ name, host }: Pick<ComputerRow, "name" | "host">) =>
  name ?? host ?? "A computer with no name";

/**
 * The other computer of these that the one answering for `row` says it is; null where it is none of
 * them. An entry of config.toml comes before one that connects by itself.
 */
export const saysItIs = (
  { id, instead }: Pick<ComputerRow, "id" | "instead">,
  computers: readonly ComputerRow[],
): ComputerRow | null =>
  computers.find((other) => other.id !== id && other.computerId === instead?.id) ?? null;

/** Who answers for `row` in place of the one connected, or of none yet, where that needs a yes. */
function answersInstead(row: ComputerRow, is: ComputerRow | null): string {
  const known =
    is === null
      ? "one Bazhen here knew already"
      : `${nameOf(is)}, which ${is.isConnectedTo ? "you connected already" : "connects to this one by itself"}`;
  if (row.computerId === null) return `The computer that answers there says it is ${known}.`;
  const another = "Another Bazhen answers there now than the one you connected.";
  return is === null ? another : `${another} It says it is ${known}.`;
}

/** How one stands that isn't connected, though the person connected it or it connects by itself. */
function awayOf(row: ComputerRow, is: ComputerRow | null): string {
  if (row.held === "another_computer") return answersInstead(row, is);
  if (row.held !== null) return HELD[row.held](nameOf(row));
  return row.ssh === null
    ? "Not connected now. It connects to this computer by itself."
    : "Not connected.";
}

const STANDING: Readonly<
  Record<ComputerRow["state"], (row: ComputerRow, is: ComputerRow | null) => string>
> = {
  unusable: ({ problem }) => `Can't be connected: ${problem ?? "its entry can't be read"}.`,
  unconfirmed: () => "Not connected. Bazhen connects to it once you press Connect.",
  changed: () =>
    "Its entry in config.toml changed since you pressed Connect. Bazhen connects to it once you press it again.",
  connecting: () => "Connecting…",
  connected: ({ ssh }) => (ssh === null ? "Connected from there." : "Connected."),
  away: awayOf,
};

/** How this computer stands with another; `is` is what `saysItIs` finds for it. */
export const standingOf = (row: ComputerRow, is: ComputerRow | null = null): string =>
  STANDING[row.state](row, is);

const SOON =
  "While this page is open Bazhen tries again at least every minute, and at once when you press Try again.";
const RARELY = "Bazhen tries again every 15 minutes, and at once when you press Try again.";

const TRIES: Readonly<Record<Held, string | null>> = {
  connecting: null,
  another_computer: null,
  not_connected: null,
  unreachable: SOON,
  not_running: SOON,
  no_bazhen: RARELY,
  no_ssh: RARELY,
  not_let_in: RARELY,
  host_unknown: RARELY,
  older_here: RARELY,
  older_there: RARELY,
  name_taken: RARELY,
  refused: RARELY,
};

/** When Bazhen tries again by itself, where Try again can hurry it; null where it doesn't. */
export const triesOf = ({ state, held }: ComputerRow): string | null =>
  state === "away" && held !== null ? TRIES[held] : null;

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
    "Its name is taken here, by this computer or another. Forget or disconnect that other one if it is gone, else give one of the two another name in its config.toml.",
  no_name: "It has no name agents can write to. Give it one in its config.toml, under [computer].",
};

/** Why a press did nothing, or that nobody knows: a lost answer has no code of the daemon's. */
export function notDone(error: unknown): string {
  const isRefused = typeof refusalOf(error).code === "string";
  return `${isRefused ? "Nothing was changed" : "It isn't known whether that worked"}: ${messageOf(error)}`;
}
