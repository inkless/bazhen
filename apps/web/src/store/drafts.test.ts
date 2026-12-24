import type { NeedRow } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import { createDrafts } from "./drafts.ts";

const asked = (id: string): NeedRow => ({
  actions: ["reply", "dismiss"],
  agentId: null,
  agentLabel: null,
  agentShortLabel: null,
  answersInTerminal: false,
  closeText: null,
  closedAt: null,
  detail: null,
  device: null,
  id,
  kind: "escalation",
  label: "Question",
  openedAt: "2026-12-20T10:00:00Z",
  openedEvent: 1,
  project: null,
  reopenable: false,
  source: "attention",
  summary: "Which branch?",
  summaryCut: false,
  tone: "attention",
});
const a = asked("a");
const b = asked("b");

/** The ids of the items whose cards `drafts` keeps. */
const held = (drafts: ReturnType<typeof createDrafts>) => drafts.held().map(({ id }) => id);

describe("createDrafts", () => {
  it("keeps each item's words apart, and holds its card for them until they are discarded", () => {
    const drafts = createDrafts();
    drafts.write(a, "main");
    drafts.write(b, "both");
    const before = [drafts.of("a")?.text, drafts.of("b")?.text, held(drafts)];
    drafts.discard("a");
    expect([before, drafts.of("a"), held(drafts)]).toEqual([
      ["main", "both", ["a", "b"]],
      undefined,
      ["b"],
    ]);
  });

  it("holds an empty box's card only while focus is in it", () => {
    const drafts = createDrafts();
    drafts.enter(a);
    const during = held(drafts);
    drafts.leave("a");
    expect([during, held(drafts), drafts.of("a")]).toEqual([["a"], [], undefined]);
  });

  it("keeps words put away without holding their card, until their box shows again", () => {
    const drafts = createDrafts();
    drafts.write(a, "main");
    drafts.putAway("a");
    const away = [drafts.of("a")?.text, held(drafts)];
    drafts.takeUp("a");
    expect([away, held(drafts)]).toEqual([["main", []], ["a"]]);
  });

  it("drops the words sent, but not those written since", () => {
    const drafts = createDrafts();
    drafts.write(a, "main");
    drafts.land(a, "main");
    drafts.write(b, "both");
    drafts.write(b, "both, marked");
    drafts.land(b, "both");
    expect([drafts.of("a"), drafts.of("b")?.text]).toEqual([undefined, "both, marked"]);
  });

  it("gives the same held items through each letter typed", () => {
    const drafts = createDrafts();
    drafts.write(a, "m");
    const first = drafts.held();
    drafts.write(a, "ma");
    expect(drafts.held()).toBe(first);
  });
});
