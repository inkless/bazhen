import { describe, expect, it } from "vitest";
import { byItself, computerRow, heldRow } from "../../subjects/computers.fixture.ts";
import { mayRetry, nameOf, notDone, standingOf, waitingOf, writtenAs } from "./computer-words.ts";

describe("standingOf", () => {
  it.each([
    [computerRow(), null],
    [computerRow({ state: "connecting" }), "Connecting…"],
    [byItself(), "Turned on at Mac. Turn it off there."],
    [byItself({ state: "away" }), "Turned on at Mac, which isn't connected now."],
    [heldRow("not_running"), "Bazhen isn't running on Mac."],
    [heldRow("another_computer"), "Another Bazhen answers there now."],
  ])("says how %o stands", (row, said) => {
    expect(standingOf(row, "Mac")).toBe(said);
  });
});

it("has Try again only for one that this computer connects to and can't reach", () => {
  const rows = [
    heldRow("unreachable"),
    heldRow("another_computer"),
    heldRow("connecting"),
    computerRow(),
    byItself({ state: "away" }),
  ];
  expect(rows.map(mayRetry)).toEqual([true, true, false, false, false]);
});

it("says what agents write only where that isn't the name shown, in small letters", () => {
  const named = [computerRow(), computerRow({ called: "work-mac" }), heldRow("unreachable")];
  expect(named.map((row) => writtenAs(row, "Mac"))).toEqual([null, "work-mac", null]);
  expect(writtenAs(computerRow({ name: "my-mac" }), "My Mac")).toBe("my-mac");
});

it("calls a computer by its name, else by its host's, else says that it has none", () => {
  const host = "mac.local";
  expect(
    [
      { name: "mac", host },
      { name: null, host },
      { name: null, host: null },
    ].map(nameOf),
  ).toEqual(["mac", "mac.local", "A computer with no name"]);
});

it("counts one message that waits as one", () => {
  expect([1, 2].map(waitingOf)).toEqual(["1 message waits for it.", "2 messages wait for it."]);
});

it("says that nothing was changed only where the daemon said no", () => {
  const no = Object.assign(new Error("no"), {
    problem: { code: "conflict", message: "no", retryable: false },
  });
  expect([no, new Error("lost")].map(notDone)).toEqual([
    "Nothing was changed: no",
    "It isn't known whether that worked: lost",
  ]);
});
