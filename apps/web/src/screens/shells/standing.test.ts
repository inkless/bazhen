import { describe, expect, it } from "vitest";
import { NOW, ago, shellRow } from "./shells.fixture.ts";
import { type ShellFacts, shellStanding } from "./standing.ts";

const stands = (over: Partial<ShellFacts>, closedAt?: number) => {
  const { word, offers } = shellStanding({ ...shellRow("a"), ...over }, NOW, closedAt);
  return [word, ...offers];
};

const FAILED = ["failed to start", "try-again", "dismiss"];

/** How a shell on a holder this Bazhen can't fully serve stands, in `state` with a program running. */
const onOldHolder = (state: "running" | "exited") =>
  shellStanding(shellRow("a", { state, busy: true, needsRestart: true }), NOW);

describe("shellStanding", () => {
  it("is running only while a program runs in its foreground", () => {
    expect([stands({ busy: true }), stands({ busy: false })]).toEqual([["running"], ["idle"]]);
  });

  it("stops answering, and can be force closed, once it has been opening for 10 seconds", () => {
    expect(
      [9, 10].map((s) => stands({ state: "creating", started: false, creatingSince: ago(s) })),
    ).toEqual([["starting"], ["not answering", "force-close"]]);
  });

  it("says how long it hasn't answered", () => {
    const stuck = shellRow("a", { state: "creating", creatingSince: ago(48) });
    expect(shellStanding(stuck, NOW).notice).toBe("Not answering for 48s. Holds a start slot.");
  });

  it("counts its wait from when it was opened when it has no time it began, or none it can read", () => {
    const waits = [undefined, null, "soon"].flatMap((creatingSince) =>
      [9, 10].map((s) => stands({ state: "creating", creatingSince, openedAt: ago(s) })[0]),
    );
    expect(waits).toEqual([
      "starting",
      "not answering",
      "starting",
      "not answering",
      "starting",
      "not answering",
    ]);
  });

  it("isn't answering, for no time said, when it has no time to count from", () => {
    const { word, notice } = shellStanding(
      shellRow("a", { state: "creating", openedAt: null }),
      NOW,
    );
    expect([word, notice]).toEqual(["not answering", "Not answering. Holds a start slot."]);
  });

  it("needs a restart, with a warning lamp and no restart the daemon would refuse, on an old holder", () => {
    expect(
      [onOldHolder("running"), onOldHolder("exited")].map(({ lamp, word, offers }) => [
        lamp,
        word,
        offers,
      ]),
    ).toEqual([
      ["failing", "needs a restart", []],
      ["failing", "needs a restart", []],
    ]);
  });

  it("says exited, closed and unknown, of which only unknown has a warning lamp", () => {
    const shown = (["exited", "closed", "unknown"] as const).map((state) => {
      const { lamp, word } = shellStanding(shellRow("a", { state }), NOW);
      return [lamp, word];
    });
    expect(shown).toEqual([
      ["idle", "exited"],
      ["idle", "closed"],
      ["not-answering", "unknown"],
    ]);
  });

  it("is closing, however long it takes, when it had a terminal to end", () => {
    expect(stands({ state: "closing", started: true }, NOW - 60_000)).toEqual(["closing"]);
  });

  it("has failed to start once a close of one that never started goes 5 seconds unanswered", () => {
    expect(
      [4999, 5000].map((ms) => stands({ state: "closing", started: false }, NOW - ms)),
    ).toEqual([["closing"], FAILED]);
  });

  it("has failed to start when it is closing, never started, and this page didn't close it", () => {
    expect(stands({ state: "closing", started: false })).toEqual(FAILED);
  });

  it("has failed to start as soon as Bazhen gives up on it, though this page just closed it", () => {
    expect(stands({ state: "closing", started: false, givenUp: true }, NOW)).toEqual(FAILED);
  });

  it("offers to type the last command back only where one was kept", () => {
    expect([true, false].map((retypeable) => stands({ state: "lost", retypeable }))).toEqual([
      ["lost", "restart-and-type", "dismiss"],
      ["lost", "restart", "dismiss"],
    ]);
  });

  it("can be tried again when it is recorded failed", () => {
    expect(stands({ state: "failed", started: false })).toEqual(FAILED);
  });
});
