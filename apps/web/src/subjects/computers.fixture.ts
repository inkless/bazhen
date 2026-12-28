import type { ComputerRow, TurnedAwayRow } from "./computers.ts";
import { wireId } from "./subjects.fixture.ts";

/** One config.toml names, which the person hasn't connected, or what `more` makes of it. */
export const computerRow = (more: Partial<ComputerRow> = {}): ComputerRow => ({
  id: `entry:${more.name ?? "mac"}`,
  name: "mac",
  called: null,
  ssh: `my-${more.name ?? "mac"}`,
  state: "unconfirmed",
  problem: null,
  isConnectedTo: false,
  computerId: null,
  host: null,
  held: null,
  said: null,
  since: null,
  waiting: 0,
  instead: null,
  ...more,
});

/** One the person connected, which can't be reached for `held`. */
export const heldRow = (
  held: NonNullable<ComputerRow["held"]>,
  more: Partial<ComputerRow> = {},
): ComputerRow =>
  computerRow({
    state: "away",
    isConnectedTo: true,
    computerId: wireId("host", 1),
    host: "mac.local",
    held,
    since: "2026-12-28T10:02:00.000Z",
    ...more,
  });

/** One that connects to this computer by itself. */
export const byItself = (more: Partial<ComputerRow> = {}): ComputerRow =>
  computerRow({
    id: wireId("host", 2),
    name: "laptop",
    ssh: null,
    state: "connected",
    computerId: wireId("host", 2),
    host: "laptop.local",
    ...more,
  });

export const turnedAwayRow = (more: Partial<TurnedAwayRow> = {}): TurnedAwayRow => ({
  id: wireId("host", 3),
  name: "laptop",
  host: "laptop-new",
  why: "name_taken",
  at: "2026-12-28T10:05:00.000Z",
  ...more,
});

/** The view of `computers`, as the daemon serves it. */
export const computersBody = (
  computers: readonly ComputerRow[],
  turnedAway: readonly TurnedAwayRow[] = [],
  fields: { problem?: string | null; mayAct?: boolean; calledThere?: string | null } = {},
) => ({
  fields: { problem: null, mayAct: true, calledThere: "pc", ...fields },
  lists: {
    computers: computers.map((row) => ({ ...row })),
    turnedAway: turnedAway.map((row) => ({ ...row })),
  },
});
