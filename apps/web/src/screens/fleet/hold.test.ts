import { describe, expect, it } from "vitest";
import { fleetLine } from "./fleet.fixture.ts";
import { type Fleet, arrange, changesBetween } from "./hold.ts";
import type { FleetRow } from "./line.ts";

const rows = (...ids: string[]) => ids.map((id) => fleetLine(id));

/** A fleet whose one project lists `agents`, all that are live, with `ended` after it. */
const fleet = (agents: FleetRow[], ended: FleetRow[] = []): Fleet => ({
  complete: true,
  groups: [{ id: "g", project: "lark", agentIds: agents.map(({ id }) => id) }],
  agents,
  ended,
});

const ids = (lines: readonly FleetRow[]) => lines.map(({ id }) => id).join("");

/** What a list draws of `now` while it holds `held`: its live ids, its ended ids, and its count. */
function drawn(now: Fleet, held: Fleet | null) {
  const { projects, ended, updates } = arrange(now, held);
  return [ids(projects.flatMap(({ lines }) => lines)), ids(ended), updates];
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
    expect(drawn(fleet(rows("b", "a"), rows("x")), null)).toEqual(["ba", "x", 0]);
  });

  it("keeps each line in its held place, a new one waiting and one gone staying", () => {
    expect(drawn(fleet(rows("d", "c", "a")), fleet(rows("a", "b", "c")))).toEqual(["abc", "", 3]);
  });

  it("says in a held place what the agent says now, ended ones included", () => {
    const now = fleet([fleetLine("a", { needsYou: true })], [fleetLine("b", { state: "closed" })]);
    const { projects } = arrange(now, fleet(rows("a", "b")));
    const said = projects.flatMap(({ lines }) => lines.map((l) => [l.id, l.needsYou, l.state]));
    expect(said).toEqual([
      ["a", true, "running"],
      ["b", false, "closed"],
    ]);
  });

  it("says one gone from all that are live has ended, but not one gone from a cut list", () => {
    const held = fleet([fleetLine("a"), fleetLine("b", { needsYou: true })]);
    const now = fleet(rows("a"));
    const states = [now, { ...now, complete: false }].map((one) =>
      arrange(one, held).projects.flatMap(({ lines }) => lines.map(({ state }) => state)),
    );
    expect(states).toEqual([
      ["running", "ended"],
      ["running", "running"],
    ]);
  });

  it("holds the ended agents too, showing those asked for since after them", () => {
    const held = fleet(rows("a"), rows("x", "y"));
    expect(drawn(fleet(rows("a"), rows("w", "x", "y", "z")), held)).toEqual(["a", "xyz", 1]);
  });

  it("draws an agent that ended while held once, in its live place", () => {
    const held = fleet(rows("a", "b"), rows("x"));
    expect(drawn(fleet(rows("a"), rows("b", "x")), held)).toEqual(["ab", "x", 1]);
  });

  it("draws an agent that ended while held once when the ended are shown after", () => {
    const ended = rows("b", "x");
    expect(drawn(fleet(rows("a"), ended), fleet(rows("a", "b"), ended))).toEqual(["ab", "x", 1]);
  });
});
