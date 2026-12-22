import { describe, expect, it } from "vitest";
import { inPlace } from "./hold.ts";
import { shellRow } from "./shells.fixture.ts";

const group = (...shells: ReturnType<typeof shellRow>[]) => [{ id: "dir", path: "/srv", shells }];

/** What each shell drawn of `now`, in the places of a and b, says of itself. */
const said = (now: Parameters<typeof inPlace>[0], complete: boolean) =>
  inPlace(now, group(shellRow("a"), shellRow("b")), complete).flatMap(({ shells }) =>
    shells.map(({ id, state, busy }) => [id, state, busy]),
  );

describe("inPlace", () => {
  it("keeps each shell's place, says what it says now, and leaves out one that came", () => {
    const now = group(shellRow("c"), shellRow("b"), shellRow("a", { busy: true }));
    expect(said(now, true)).toEqual([
      ["a", "running", true],
      ["b", "running", false],
    ]);
  });

  it("says one gone from every open shell is closed, but not one gone from a cut list", () => {
    const now = group(shellRow("a"));
    expect([said(now, true)[1], said(now, false)[1]]).toEqual([
      ["b", "closed", false],
      ["b", "running", false],
    ]);
  });
});
