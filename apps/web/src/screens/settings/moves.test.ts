import { describe, expect, it } from "vitest";
import { orderAfter, toPlace } from "./moves.ts";

const rows = (ids: string) => ids.split("").map((id) => ({ id }));
const after = (ids: string, ...moves: readonly (readonly [string, string | null])[]) =>
  orderAfter(
    rows(ids),
    moves.map(([id, before]) => ({ id, before })),
  )
    .map(({ id }) => id)
    .join("");

describe("orderAfter", () => {
  it("does each move in turn, before a row or last", () => {
    expect([after("abcd", ["d", "b"]), after("abcd", ["a", null], ["c", "b"])]).toEqual([
      "adbc",
      "cbda",
    ]);
  });

  it("changes nothing for a move already done, or of or before a row that has gone", () => {
    expect([
      after("abc", ["a", "b"]),
      after("abc", ["c", null]),
      after("abc", ["x", "a"]),
      after("abc", ["a", "x"]),
    ]).toEqual(["abc", "abc", "abc", "abc"]);
  });
});

describe("toPlace", () => {
  it("names the row that is to follow, up or down the list, and none at its end", () => {
    const four = rows("abcd");
    expect([toPlace(four, "c", 0), toPlace(four, "b", 2), toPlace(four, "b", 3)]).toEqual([
      "a",
      "d",
      null,
    ]);
  });

  it("puts the row at the place asked for, wherever it was", () => {
    const four = rows("abcd");
    const places = four.flatMap(({ id }) =>
      [0, 1, 2, 3].map((to) => after("abcd", [id, toPlace(four, id, to)]).indexOf(id) - to),
    );
    expect(new Set(places)).toEqual(new Set([0]));
  });
});
