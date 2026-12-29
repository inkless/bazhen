import { describe, expect, it } from "vitest";
import { byItself, computerRow, heldRow } from "../../subjects/computers.fixture.ts";
import { wireId } from "../../subjects/subjects.fixture.ts";
import { nameOf, notDone, saysItIs, standingOf, triesOf, waitingOf } from "./computer-words.ts";

describe("standingOf", () => {
  it.each([
    [computerRow(), "Not connected. Bazhen connects to it once you press Connect."],
    [
      computerRow({ state: "unusable", problem: "its ssh is missing" }),
      "Can't be connected: its ssh is missing.",
    ],
    [computerRow({ state: "connected" }), "Connected."],
    [byItself(), "Connected from there."],
    [byItself({ state: "away" }), "Not connected now. It connects to this computer by itself."],
    [heldRow("not_running"), "Bazhen isn't running on mac."],
    [heldRow("no_bazhen", { name: null }), "No Bazhen was found on mac.local. Install it there."],
    [heldRow("another_computer"), "Another Bazhen answers there now than the one you connected."],
  ])("says how %o stands", (row, said) => {
    expect(standingOf(row)).toBe(said);
  });
});

it("says of another that answers in one's place which it says it is", () => {
  const instead = { id: wireId("host", 2), name: null, host: "laptop.local" };
  const row = heldRow("another_computer", { instead });
  expect(standingOf(row, saysItIs(row, [row, byItself()]))).toBe(
    "Another Bazhen answers there now than the one you connected. It says it is laptop, which connects to this one by itself.",
  );
  expect(saysItIs(row, [row, computerRow()])).toBeNull();
});

describe("triesOf", () => {
  it("says every minute only of one that may come back by itself", () => {
    const tries = (["unreachable", "not_running", "not_let_in", "refused"] as const).map((held) =>
      triesOf(heldRow(held))?.includes("every minute"),
    );
    expect(tries).toEqual([true, true, false, false]);
  });

  it("says nothing of one that isn't tried by itself, or that is connected", () => {
    const rows = [
      heldRow("another_computer"),
      heldRow("not_connected"),
      computerRow({ state: "connected" }),
      byItself({ state: "away" }),
    ];
    expect(rows.map(triesOf)).toEqual([null, null, null, null]);
  });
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
