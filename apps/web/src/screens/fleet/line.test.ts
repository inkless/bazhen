import { ActivityValue, AgentState } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { ago, changedAt, contextTone, ended, lampOf, paceOf, presetNameOf, since } from "./line.ts";

const AT = "2026-12-20T10:00:00Z";
const later = (seconds: number) => Date.parse(AT) + seconds * 1000;
const iso = (seconds: number) => new Date(later(seconds)).toISOString();

describe("lampOf", () => {
  it("shows a running agent by what its harness last reported", () => {
    expect(
      ActivityValue.options.map((activity) =>
        lampOf({ state: "running", activity, needsYou: false, startPhase: null, remote: false }),
      ),
    ).toEqual([
      { lamp: "working", word: "working" },
      { lamp: "needs-you", word: "needs you" },
      { lamp: "needs-you", word: "needs you" },
      { lamp: "idle", word: "idle" },
      { lamp: "finished", word: "finished" },
      { lamp: "failing", word: "failing" },
      { lamp: "failing", word: "limited" },
      { lamp: "idle", word: "unknown" },
    ]);
  });

  it("shows a running agent its harness hasn't reported on as idle", () => {
    expect(
      lampOf({
        state: "running",
        activity: null,
        needsYou: false,
        startPhase: null,
        remote: false,
      }),
    ).toEqual({
      lamp: "idle",
      word: "idle",
    });
  });

  it("shows an agent that isn't running by its state, whatever it last reported", () => {
    expect(
      AgentState.options.map((state) =>
        lampOf({ state, activity: "working", needsYou: false, startPhase: null, remote: false }),
      ),
    ).toEqual([
      { lamp: "starting", word: "starting" },
      { lamp: "working", word: "working" },
      { lamp: "idle", word: "exited" },
      { lamp: "idle", word: "unknown" },
      { lamp: "lost", word: "lost" },
      { lamp: "closing", word: "closing" },
      { lamp: "idle", word: "closed" },
      { lamp: "failed-to-start", word: "failed to start" },
    ]);
  });

  it("says of a running one elsewhere that its computer can't be reached, but not over its asking", () => {
    const line = { state: "running", activity: "unknown", startPhase: null, remote: true } as const;
    expect([
      lampOf({ ...line, needsYou: false }),
      lampOf({ ...line, needsYou: true }),
      lampOf({ ...line, needsYou: false, state: "exited" }),
      lampOf({ ...line, needsYou: false, activity: "working" }),
    ]).toEqual([
      { lamp: "idle", word: "no connection" },
      { lamp: "needs-you", word: "needs you" },
      { lamp: "idle", word: "exited" },
      { lamp: "working", word: "working" },
    ]);
  });

  it("shows an agent whose launcher starts its server as starting", () => {
    const line = { state: "starting", activity: null, needsYou: false, remote: false } as const;
    expect(lampOf({ ...line, startPhase: "launching" })).toEqual({
      lamp: "starting",
      word: "starting",
    });
  });

  it("shows a starting agent as installing while its start is, unless it needs you", () => {
    const line = { activity: null, startPhase: "installing", remote: false } as const;
    expect([
      lampOf({ ...line, state: "starting", needsYou: false }),
      lampOf({ ...line, state: "starting", needsYou: true }),
      lampOf({ ...line, state: "running", needsYou: false }),
    ]).toEqual([
      { lamp: "starting", word: "installing" },
      { lamp: "needs-you", word: "needs you" },
      { lamp: "idle", word: "idle" },
    ]);
  });

  it("shows an agent that needs you as that, whatever its report, until it has ended", () => {
    expect(
      AgentState.options.map((state) =>
        lampOf({ state, activity: "working", needsYou: true, startPhase: null, remote: false }),
      ),
    ).toEqual([
      { lamp: "needs-you", word: "needs you" },
      { lamp: "needs-you", word: "needs you" },
      { lamp: "needs-you", word: "needs you" },
      { lamp: "needs-you", word: "needs you" },
      { lamp: "needs-you", word: "needs you" },
      { lamp: "needs-you", word: "needs you" },
      { lamp: "idle", word: "closed" },
      { lamp: "failed-to-start", word: "failed to start" },
    ]);
  });
});

describe("an agent that has gone", () => {
  it("shows that it has ended, whatever it last reported or waited on", () => {
    const gone = {
      state: "ended",
      activity: "working",
      needsYou: true,
      startPhase: null,
      remote: false,
    } as const;
    expect([lampOf(gone), ended(gone.state)]).toEqual([{ lamp: "idle", word: "ended" }, true]);
  });
});

describe("ended", () => {
  it("is closed or failed to start, and no other state", () => {
    expect(AgentState.options.filter(ended)).toEqual(["closed", "failed"]);
  });
});

describe("changedAt", () => {
  it("is the headline's time when it came after the lamp's last change", () => {
    expect(changedAt({ headline: { text: "Tests pass", at: iso(30) }, stateChangedAt: AT })).toBe(
      iso(30),
    );
  });

  it("is the lamp's last change when it came after the headline, or there is none", () => {
    expect([
      changedAt({ headline: { text: "Tests pass", at: AT }, stateChangedAt: iso(30) }),
      changedAt({ headline: null, stateChangedAt: iso(30) }),
    ]).toEqual([iso(30), iso(30)]);
  });

  it("is whichever of the two is a time when the other isn't", () => {
    expect([
      changedAt({ headline: { text: "Tests pass", at: "soon" }, stateChangedAt: AT }),
      changedAt({ headline: { text: "Tests pass", at: AT }, stateChangedAt: "soon" }),
    ]).toEqual([AT, AT]);
  });
});

describe("since", () => {
  it("says how long ago in the largest whole unit, short", () => {
    expect(
      [
        0.5,
        1,
        59,
        60,
        3599,
        3600,
        86_399,
        86_400,
        3 * 86_400,
        7 * 86_400 - 1,
        7 * 86_400,
        21 * 86_400,
      ].map((s) => since(AT, later(s))),
    ).toEqual(["now", "1s", "59s", "1m", "59m", "1h", "23h", "1d", "3d", "6d", "1w", "3w"]);
  });

  it("says nothing for a time it can't read", () => {
    expect(since("soon", later(0))).toBe("");
  });

  it("says now for a time ahead of the page's clock", () => {
    expect(since(iso(5), later(0))).toBe("now");
  });
});

describe("ago", () => {
  it("follows a verb, and says nothing for a time it can't read", () => {
    expect([ago(AT, later(0)), ago(AT, later(7200)), ago("soon", later(0))]).toEqual([
      "just now",
      "2h ago",
      "",
    ]);
  });
});

describe("contextTone", () => {
  it("is neutral below 80%, caution from 80%, and attention from 95%", () => {
    expect([0, 79.9, 80, 94.9, 95, 100].map(contextTone)).toEqual([
      "neutral",
      "neutral",
      "caution",
      "caution",
      "attention",
      "attention",
    ]);
  });
});

describe("presetNameOf", () => {
  it("is the preset's title, or its key where there is no such preset, and null for no preset", () => {
    expect([
      presetNameOf({ labels: { preset: "qa" } }, { title: "QA tester" }),
      presetNameOf({ labels: { preset: "worker" } }, { title: "Worker" }),
      presetNameOf({ labels: { preset: "coordinator" } }, undefined),
      presetNameOf({ labels: {} }, undefined),
    ]).toEqual(["QA tester", "Worker", "Coordinator", null]);
  });
});

const changed = (seconds: number) => ({ headline: null, stateChangedAt: iso(seconds) });

describe("paceOf", () => {
  it("is a second while any age is counted in seconds, and half a minute once none is", () => {
    const pace = paceOf([changed(0), changed(100)]);
    expect([pace(later(100)), pace(later(159)), pace(later(160))]).toEqual([1000, 1000, 30_000]);
  });
});
