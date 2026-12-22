import { describe, expect, it } from "vitest";
import { type OpenShell, hasTerminal, shellNotice } from "./notice.ts";
import { NOW, ago, openShell } from "./shells.fixture.ts";
import type { StandingKind } from "./standing.ts";

const says = (kind: StandingKind, over: Partial<OpenShell> = {}) =>
  shellNotice(kind, openShell(over), NOW);

describe("shellNotice", () => {
  it("says nothing of a shell that is well", () => {
    expect([says("running"), says("idle")]).toEqual([null, null]);
  });

  it("counts down to when Bazhen gives up, only while that is said and still to come", () => {
    const ends = [ago(-72), ago(-9), ago(1), null].map((givesUpAt) =>
      says("not-answering", { givesUpAt })?.text.split("until it does.")[1]?.trim(),
    );
    expect(ends).toEqual([
      "Bazhen gives up on it in 1m 12s.",
      "Bazhen gives up on it in 9s.",
      "",
      "",
    ]);
  });

  it("says a closing shell's start slot is free only when it never started", () => {
    expect([false, true, null].map((started) => says("closing", { started })?.text)).toEqual([
      "Its start slot is free.",
      "",
      "",
    ]);
  });

  it("says why a shell failed, where that was recorded", () => {
    const reasons = [{ reason: "open_rejected" }, { reason: "daemon_restart" }, null] as const;
    expect(reasons.map((failure) => says("failed", { failure })?.text)).toEqual([
      "Its terminal couldn't be opened.",
      "Bazhen restarted while it was opening.",
      "",
    ]);
  });

  it("says a restart types the last command only where one was kept", () => {
    expect(
      [true, false].map((retypeable) =>
        says("lost", { retypeable })?.text.includes("types its last"),
      ),
    ).toEqual([true, false]);
  });

  it("names the process to check only of a holder it can't speak to and knows, with a time to check it by", () => {
    const needs = [
      [{ holderPid: 4312, served: false }, ago(3000)],
      [{ holderPid: 4312, served: true }, ago(3000)],
      [{ holderPid: null, served: false }, ago(3000)],
      [{ holderPid: 4312, served: false }, null],
    ] as const;
    expect(
      needs.map(
        ([needsRestart, openedAt]) => says("needs-restart", { needsRestart, openedAt })?.command,
      ),
    ).toEqual([
      "env TZ=UTC0 LC_ALL=C ps -o comm=,lstart= -p 4312",
      undefined,
      undefined,
      undefined,
    ]);
  });

  it("says when the shell opened, in UTC as ps prints it, beside the process to check", () => {
    const needsRestart = { holderPid: 4312, served: false };
    const times = ["2026-12-20T01:15:07-08:00", "2026-12-03T04:05:06Z"].map(
      (openedAt) =>
        says("needs-restart", { needsRestart, openedAt })?.text.match(/later, at (.*) UTC\./)?.[1],
    );
    expect(times).toEqual(["Sun Dec 20 09:15:07 2026", "Thu Dec  3 04:05:06 2026"]);
  });
});

describe("hasTerminal", () => {
  it("is so only in the states the daemon lets a view attach in", () => {
    const states = [
      "creating",
      "running",
      "exited",
      "unknown",
      "lost",
      "closing",
      "closed",
      "failed",
    ] as const;
    expect(states.filter((state) => hasTerminal(openShell({ state })))).toEqual([
      "running",
      "exited",
      "unknown",
    ]);
  });

  it("isn't so on a holder Bazhen can't speak to", () => {
    expect(
      [true, false].map((served) =>
        hasTerminal(openShell({ needsRestart: { holderPid: 4312, served } })),
      ),
    ).toEqual([true, false]);
  });
});
