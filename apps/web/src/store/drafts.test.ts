import type { NeedRow } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import type { Unpaired } from "../client/pass.ts";
import { DISMISSED_MS, type Drafts, createDrafts } from "./drafts.ts";

const asked = (id: string): NeedRow => ({
  actions: ["reply", "dismiss"],
  agentId: null,
  agentLabel: null,
  agentShortLabel: null,
  answersInTerminal: false,
  refusesAt: null,
  unanswered: false,
  closeText: null,
  closedAt: null,
  detail: null,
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

/** The drafts over a client that `unpair` has refused, with what they left for later. */
function made() {
  const refused: ((why: Unpaired) => void)[] = [];
  const waits: { run: () => void; ms: number }[] = [];
  const drafts = createDrafts(
    {
      onUnpaired: (listener) => {
        refused.push(listener);
        return () => undefined;
      },
    },
    (run, ms) => waits.push({ run, ms }),
  );
  return {
    drafts,
    waits,
    unpair: (why: Unpaired = "removed") => refused.forEach((listener) => listener(why)),
    /** The oldest wait ends. */
    pass: () => waits.shift()?.run(),
  };
}

/** The ids of the items whose cards `drafts` keeps. */
const held = (drafts: Drafts) => drafts.held().map(({ id }) => id);

describe("createDrafts", () => {
  it("keeps each item's words apart, and holds its card for them until they are discarded", () => {
    const { drafts } = made();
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
    const { drafts } = made();
    drafts.enter(a);
    const during = held(drafts);
    drafts.leave("a");
    expect([during, held(drafts), drafts.of("a")]).toEqual([["a"], [], undefined]);
  });

  it("keeps words put away without holding their card, until their box shows again", () => {
    const { drafts } = made();
    drafts.write(a, "main");
    drafts.putAway("a");
    const away = [drafts.of("a")?.text, held(drafts)];
    drafts.takeUp("a");
    expect([away, held(drafts)]).toEqual([["main", []], ["a"]]);
  });

  it("drops the words sent, but not those written since", () => {
    const { drafts } = made();
    drafts.write(a, "main");
    drafts.land(a, "main");
    drafts.write(b, "both");
    drafts.write(b, "both, marked");
    drafts.land(b, "both");
    expect([drafts.of("a"), drafts.of("b")?.text]).toEqual([undefined, "both, marked"]);
  });

  it("lets a denial's reason go once the agent has it, and keeps it where it may not", () => {
    const { drafts } = made();
    for (const [row, given] of [
      [a, true],
      [b, false],
      [asked("c"), undefined],
    ] as const) {
      drafts.write(row, "Not on main.");
      drafts.denied(row, "Not on main.", given);
    }
    expect([
      drafts.of("a"),
      drafts.of("b")?.outcome,
      drafts.of("c")?.outcome,
      held(drafts),
    ]).toEqual([undefined, "untold", "unknown", ["b", "c"]]);
  });

  it("gives the same held items through each letter typed", () => {
    const { drafts } = made();
    drafts.write(a, "m");
    const first = drafts.held();
    drafts.write(a, "ma");
    expect(drafts.held()).toBe(first);
  });

  it("keeps an item's card as the item is now, once it changes", () => {
    const { drafts } = made();
    drafts.write(a, "main");
    const renamed = { ...a, agentLabel: "lark-3" };
    drafts.follow(renamed);
    drafts.follow(b);
    expect([drafts.held(), drafts.of("b")]).toEqual([[renamed], undefined]);
  });

  it("forgets every word once the daemon refuses this browser", () => {
    const { drafts, unpair } = made();
    drafts.write(a, "main");
    drafts.enter(b);
    unpair();
    expect([drafts.of("a"), drafts.of("b"), drafts.held()]).toEqual([undefined, undefined, []]);
  });

  it.each(["new", "here"] as const)("keeps every word of a browser that pairs again: %s", (why) => {
    const { drafts, unpair } = made();
    drafts.write(a, "main");
    unpair(why);
    expect(drafts.of("a")?.text).toBe("main");
  });

  it("frees a dismissed item's words after a while, unless its box has shown again", () => {
    const { drafts, waits, pass } = made();
    drafts.write(a, "main");
    drafts.dismiss("a");
    const kept = [drafts.of("a")?.text, held(drafts), waits.map(({ ms }) => ms)];
    pass();
    drafts.write(b, "both");
    drafts.dismiss("b");
    drafts.takeUp("b");
    pass();
    expect([kept, drafts.of("a"), drafts.of("b")]).toEqual([
      ["main", [], [DISMISSED_MS]],
      undefined,
      { row: b, text: "both", typing: false, outcome: "none", putAway: false },
    ]);
  });

  it("frees no dismissed item's words by the wait of a dismissal since undone", () => {
    const { drafts, pass } = made();
    drafts.write(a, "main");
    drafts.dismiss("a");
    drafts.takeUp("a");
    drafts.dismiss("a");
    pass();
    const kept = drafts.of("a")?.text;
    pass();
    expect([kept, drafts.of("a")]).toEqual(["main", undefined]);
  });

  it("keeps a dismissed item's words where it is open again, though its box never showed", () => {
    const { drafts, waits, pass } = made();
    drafts.write(a, "main");
    drafts.dismiss("a");
    drafts.seeOpen(["b"], true);
    drafts.seeOpen(["a", "b"], true);
    pass();
    expect([drafts.of("a")?.text, waits]).toEqual(["main", []]);
  });

  it("frees no dismissed item's words while more are open than are known", () => {
    const { drafts, pass } = made();
    drafts.write(a, "main");
    drafts.dismiss("a");
    drafts.seeOpen(["b"], false);
    pass();
    const kept = drafts.of("a")?.text;
    drafts.seeOpen(["b"], true);
    pass();
    expect([kept, drafts.of("a")]).toEqual(["main", undefined]);
  });

  it("frees a dismissed item's words only once nobody is in its box", () => {
    const { drafts, pass } = made();
    drafts.write(a, "main");
    drafts.enter(a);
    drafts.dismiss("a");
    pass();
    const during = drafts.of("a")?.text;
    drafts.leave("a");
    pass();
    expect([during, drafts.of("a")]).toEqual(["main", undefined]);
  });
});
