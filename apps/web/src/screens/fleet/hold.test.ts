import { describe, expect, it } from "vitest";
import { fleetLine } from "./fleet.fixture.ts";
import { type Fleet, arrange, changesBetween } from "./hold.ts";
import type { FleetRow } from "./line.ts";

const rows = (...ids: string[]) => ids.map((id) => fleetLine(id));

/** A list of `agents`, none live left out. */
const fleet = (agents: FleetRow[]): Fleet => ({ complete: true, agents });

const ids = (lines: readonly FleetRow[]) => lines.map(({ id }) => id).join("");

/** What a list draws of `now` while it holds `held`: its ids and its count. */
function drawn(now: Fleet, held: Fleet | null) {
  const { lines, updates } = arrange(now, held);
  return [ids(lines), updates];
}

describe("changesBetween", () => {
  it("counts an agent that moved once, however many it passed", () => {
    expect([
      changesBetween(["a", "b", "c", "d"], ["d", "a", "b", "c"]),
      changesBetween(["a", "b", "c", "d"], ["b", "c", "d", "a"]),
      changesBetween(["a", "b", "c", "d"], ["d", "c", "b", "a"]),
    ]).toEqual([1, 1, 3]);
  });

  it("counts each that came and each that went, and none for the same order", () => {
    expect([
      changesBetween(["a", "b"], ["a", "b", "c", "d"]),
      changesBetween(["a", "b", "c"], ["b"]),
      changesBetween(["a", "b"], ["a", "b"]),
    ]).toEqual([2, 2, 0]);
  });
});

describe("arrange", () => {
  it("draws the fleet as it is while nothing is held", () => {
    expect(drawn(fleet(rows("b", "a")), null)).toEqual(["ba", 0]);
  });

  it("keeps each line in its held place, a new one waiting and one gone staying", () => {
    expect(drawn(fleet(rows("d", "c", "a")), fleet(rows("a", "b", "c")))).toEqual(["abc", 3]);
  });

  it("says in a held place what the agent says now, ended ones included", () => {
    const now = fleet([fleetLine("a", { needsYou: true })]);
    const { lines } = arrange(now, fleet(rows("a", "b")));
    const said = lines.map((l) => [l.id, l.needsYou, l.state]);
    expect(said).toEqual([
      ["a", true, "running"],
      ["b", false, "ended"],
    ]);
  });

  it("holds who stands in a section of their own, counting each that would change it once", () => {
    const none = { ...fleet(rows("a", "b", "c")), pinned: 0 };
    const two = { ...none, pinned: 2 };
    const moved = { ...fleet(rows("c", "a", "b")), pinned: 1 };
    const held = [none, two, moved].map((now) => arrange(now, none));
    expect(held.map(({ pinned, updates }) => [pinned, updates])).toEqual([
      [0, 0],
      [0, 2],
      [0, 1],
    ]);
    expect(arrange(moved, null).pinned).toBe(1);
  });

  it("says one gone from all that are live has ended, but not one gone from a cut list", () => {
    const held = fleet([fleetLine("a"), fleetLine("b", { needsYou: true })]);
    const now = fleet(rows("a"));
    const states = [now, { ...now, complete: false }].map((one) =>
      arrange(one, held).lines.map(({ state }) => state),
    );
    expect(states).toEqual([
      ["running", "ended"],
      ["running", "running"],
    ]);
  });
});
