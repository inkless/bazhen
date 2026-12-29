import type { ComputerRow, TurnedAwayRow } from "./computers.ts";
import { wireId } from "./subjects.fixture.ts";

/** The computer `mac`, which the person turned messages on for and is connected, or what `more` makes of it. */
export const computerRow = (more: Partial<ComputerRow> = {}): ComputerRow => ({
  id: wireId("host", 1),
  name: "mac",
  called: null,
  ssh: `my-${more.name ?? "mac"}`,
  state: "connected",
  host: "mac.local",
  held: null,
  said: null,
  since: null,
  waiting: 0,
  ...more,
});

/** One the person turned messages on for, which can't be reached for `held`. */
export const heldRow = (
  held: NonNullable<ComputerRow["held"]>,
  more: Partial<ComputerRow> = {},
): ComputerRow => computerRow({ state: "away", held, since: "2026-12-28T10:02:00.000Z", ...more });

/** One that connects to this computer by itself. */
export const byItself = (more: Partial<ComputerRow> = {}): ComputerRow =>
  computerRow({
    id: wireId("host", 2),
    name: "laptop",
    ssh: null,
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
  fields: {
    name?: string | null;
    host?: string;
    mayAct?: boolean;
    calledThere?: string | null;
  } = {},
) => ({
  fields: { name: "PC", host: "pc.local", mayAct: true, calledThere: "pc", ...fields },
  lists: {
    computers: computers.map((row) => ({ ...row })),
    turnedAway: turnedAway.map((row) => ({ ...row })),
  },
});
