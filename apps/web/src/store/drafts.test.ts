import type { NeedRow } from "@bazhen/protocol/web";
import { describe, expect, it } from "vitest";
import type { Unpaired } from "../client/pass.ts";
import { CARRIED_KEY, DISMISSED_MS, type Drafts, UNANSWERED, createDrafts } from "./drafts.ts";

const asked = (id: string): NeedRow => ({
  actions: ["reply", "dismiss"],
  agentId: null,
  agentLabel: null,
  agentShortLabel: null,
  answersInTerminal: false,
  agentPlace: "here",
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

/** A tab's storage, over its pages; with no `room` it drops what it is given. */
function tab(room = true) {
  const items = new Map<string, string>();
  const storage = {
    read: (key: string) => items.get(key) ?? null,
    write: (key: string, value: string | null) => {
      if (value === null) items.delete(key);
      else if (room) items.set(key, value);
    },
  };
  return { items, storage };
}

/** The drafts of a page in the tab `storage` is of, over a client that `unpair` has refused, with what they left for later. */
function made(storage = tab().storage) {
  const refused: ((why: Unpaired) => void)[] = [];
  const waits: { run: () => void; ms: number }[] = [];
  const leaves: (() => void)[] = [];
  const drafts = createDrafts(
    {
      onUnpaired: (listener) => {
        refused.push(listener);
        return () => undefined;
      },
    },
    (run, ms) => waits.push({ run, ms }),
    { storage, onLeave: (pack) => leaves.push(pack) },
  );
  return {
    drafts,
    /** The page goes, as in a reload. */
    leave: () => leaves.forEach((pack) => pack()),
    waits,
    unpair: (why: Unpaired = "removed") => refused.forEach((listener) => listener(why)),
    /** The oldest wait ends. */
    pass: () => waits.shift()?.run(),
  };
}

/** The ids of the items whose cards `drafts` keeps. */
const held = (drafts: Drafts) => drafts.held().map(({ row }) => row.id);

/** The ids of those it keeps though they closed. */
const outlasting = (drafts: Drafts) =>
  drafts.held().flatMap(({ row, outlasts }) => (outlasts ? [row.id] : []));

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
    drafts.land(a, "main", []);
    drafts.write(b, "both");
    drafts.write(b, "both, marked");
    drafts.land(b, "both", []);
    expect([drafts.of("a"), drafts.of("b")?.text]).toEqual([undefined, "both, marked"]);
  });

  it("keeps an answer picked as it keeps words, and drops what was sent but not what came since", () => {
    const { drafts } = made();
    const [first, next] = [["Tabs"], ["Spaces"]];
    drafts.pick(a, first);
    const before = [drafts.of("a")?.picks, held(drafts)];
    drafts.write(a, "in Go");
    drafts.land(a, "in Go", first);
    const landed = drafts.of("a");
    drafts.pick(b, first);
    drafts.pick(b, next);
    drafts.land(b, "", first);
    expect([before, landed, drafts.of("b")?.picks, held(drafts)]).toEqual([
      [["Tabs"], ["a"]],
      undefined,
      ["Spaces"],
      ["b"],
    ]);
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
    expect([drafts.held().map(({ row }) => row), drafts.of("b")]).toEqual([[renamed], undefined]);
  });

  it("forgets every word once the daemon refuses this browser", () => {
    const { drafts, unpair } = made();
    drafts.write(a, "main");
    drafts.enter(b);
    unpair();
    expect([drafts.of("a"), drafts.of("b"), drafts.held()]).toEqual([undefined, undefined, []]);
  });

  it.each(["new"] as const)("keeps every word of a browser that pairs again: %s", (why) => {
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
      { row: b, text: "both", picks: [], more: [], typing: false, outcome: "none", putAway: false },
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

describe("an answer picked for an item that closes", () => {
  it("keeps its card only with words beside it, with the cursor in its box, or not known to have arrived", () => {
    const { drafts } = made();
    drafts.pick(asked("picked"), ["Tabs"]);
    drafts.pick(asked("second"), ["Tabs"], 1);
    for (const id of ["worded", "typing", "unsure"]) drafts.pick(asked(id), ["Tabs"]);
    drafts.write(asked("worded"), "in Go", 1);
    drafts.enter(asked("typing"));
    drafts.doubt("unsure");
    expect([held(drafts), outlasting(drafts)]).toEqual([
      ["picked", "second", "worded", "typing", "unsure"],
      ["worded", "typing", "unsure"],
    ]);
  });

  it("goes with its card, and not before all that are open are known", () => {
    const { drafts } = made();
    drafts.pick(a, ["Tabs"]);
    drafts.write(b, "both");
    drafts.seeOpen([], false);
    const unknown = drafts.of("a")?.picks;
    drafts.seeOpen(["a"], true);
    const open = drafts.of("a")?.picks;
    drafts.seeOpen([], true);
    expect([unknown, open, drafts.of("a"), drafts.of("b")?.text]).toEqual([
      ["Tabs"],
      ["Tabs"],
      undefined,
      "both",
    ]);
  });

  it("goes as the cursor leaves its box", () => {
    const { drafts } = made();
    drafts.pick(a, ["Tabs"]);
    drafts.enter(a);
    drafts.seeOpen([], true);
    const during = drafts.of("a")?.picks;
    drafts.leave("a");
    expect([during, drafts.of("a")]).toEqual([["Tabs"], undefined]);
  });

  it("stays while a press on its card is on its way, and goes as the last one ends", () => {
    const { drafts } = made();
    drafts.pick(a, ["Tabs"]);
    const [first, second] = [drafts.startPress("a"), drafts.startPress("a")];
    drafts.seeOpen([], true);
    first();
    first();
    const during = [drafts.of("a")?.picks, outlasting(drafts)];
    second();
    expect([during, drafts.of("a"), held(drafts)]).toEqual([[["Tabs"], ["a"]], undefined, []]);
  });

  it("is kept for the undo of a dismissal, though the item closes before that is answered", () => {
    const { drafts, pass } = made();
    drafts.pick(a, ["Tabs"]);
    const end = drafts.startPress("a");
    drafts.seeOpen([], true);
    drafts.dismiss("a");
    end();
    drafts.seeOpen([], true);
    const kept = [drafts.of("a")?.picks, held(drafts)];
    pass();
    expect([kept, drafts.of("a")]).toEqual([[["Tabs"], []], undefined]);
  });
});

/** A question that offers `label` alone. */
const ask = (label: string) => ({
  question: label,
  options: [{ label, why: null, recommended: false }],
  many: false,
});

describe("the words of a page that goes", () => {
  it("are the next page's once they were to be carried, and stay in no storage", () => {
    const { items, storage } = tab();
    const before = made(storage);
    before.drafts.write(a, "main");
    before.drafts.enter(a);
    before.drafts.write(b, "the second");
    before.drafts.putAway("b");
    const isCarried = before.drafts.carry();
    const whileShown = items.size;
    before.drafts.write(a, "main, please");
    before.leave();
    const between = items.size;
    const next = made(storage);
    expect({ isCarried, whileShown, between, after: items.size }).toEqual({
      isCarried: true,
      whileShown: 0,
      between: 1,
      after: 0,
    });
    expect([next.drafts.of("a"), next.drafts.of("b"), held(next.drafts)]).toEqual([
      {
        row: a,
        text: "main, please",
        picks: [],
        more: [],
        typing: false,
        outcome: "none",
        putAway: false,
      },
      {
        row: b,
        text: "the second",
        picks: [],
        more: [],
        typing: false,
        outcome: "none",
        putAway: true,
      },
      ["a"],
    ]);
  });

  it("go over with what was picked, of the answers the item offers alone", () => {
    const { storage } = tab();
    const before = made(storage);
    const options = [{ label: "Tabs", why: null, recommended: false }];
    const offering = { ...a, asks: [{ question: null, options, many: false }] };
    before.drafts.pick(offering, ["Tabs", "Rows"]);
    before.drafts.carry();
    before.leave();
    const { drafts } = made(storage);
    expect([drafts.of("a")?.picks, held(drafts)]).toEqual([["Tabs"], ["a"]]);
  });

  it("are read from a page that knew of no answers to pick", () => {
    const { items, storage } = tab();
    items.set(CARRIED_KEY, JSON.stringify([{ row: b, text: "both", outcome: "none" }]));
    const { drafts } = made(storage);
    expect([drafts.of("b")?.text, drafts.of("b")?.picks]).toEqual(["both", []]);
  });

  it("go with it where nothing asked to carry them, or there are none", () => {
    const { items, storage } = tab();
    const unasked = made(storage);
    unasked.drafts.write(a, "main");
    unasked.leave();
    const wordless = made(storage);
    wordless.drafts.enter(a);
    const isCarried = wordless.drafts.carry();
    wordless.leave();
    expect([items.size, isCarried]).toEqual([0, true]);
  });

  it("stay behind for an item that was dismissed", () => {
    const { storage } = tab();
    const before = made(storage);
    before.drafts.write(a, "main");
    before.drafts.write(b, "the second");
    before.drafts.dismiss("a");
    before.drafts.carry();
    before.leave();
    const next = made(storage).drafts;
    expect([next.of("a"), next.of("b")?.text]).toEqual([undefined, "the second"]);
  });

  it("keep the answer to each of several questions, of those it offers, as the next page reads it", () => {
    const asks = { ...a, asks: [ask("Tabs"), ask("Code"), ask("Docs")] };
    const { storage } = tab();
    const { drafts, leave } = made(storage);
    drafts.pick(asks, ["Docs"], 2);
    drafts.write(asks, "in Go", 2);
    drafts.pick(asks, ["Tabs"], 1);
    drafts.write(asks, "ok");
    drafts.carry();
    leave();
    const next = made(storage).drafts.of("a");
    expect([next?.text, next?.picks, next?.more]).toEqual([
      "ok",
      [],
      [
        { text: "", picks: [] },
        { text: "in Go", picks: ["Docs"] },
      ],
    ]);
  });

  it("can't be carried where the tab has no room for them, which is said", () => {
    const { items, storage } = tab(false);
    const { drafts, leave } = made(storage);
    drafts.write(a, "main");
    const isCarried = drafts.carry();
    leave();
    expect([isCarried, items.size, drafts.of("a")?.text]).toEqual([false, 0, "main"]);
  });

  it.each([
    ["no JSON", "{", []],
    ["no list", "{}", []],
    [
      "a draft of no item",
      JSON.stringify([
        { row: null, text: "x" },
        { row: b, text: "y" },
      ]),
      ["b"],
    ],
    ["a draft of no words", JSON.stringify([{ row: a }, { row: b, text: "" }]), []],
  ])("are erased though they can't be read: %s", (_, left, kept) => {
    const { items, storage } = tab();
    items.set(CARRIED_KEY, left);
    const { drafts } = made(storage);
    expect([held(drafts), items.size]).toEqual([kept, 0]);
  });
});

it("keeps what was written for one of several questions since its answers were sent", () => {
  const { drafts } = made(tab().storage);
  drafts.pick(a, ["Tabs"]);
  drafts.pick(a, ["Code"], 1);
  drafts.write(a, "all of it", 2);
  const { text, picks, more } = { ...UNANSWERED, more: [], ...drafts.of("a") };
  drafts.write(a, "and soon", 2);
  drafts.land(a, text, picks, more);
  const left = drafts.of("a");
  expect([left?.picks, left?.more, left?.outcome]).toEqual([
    [],
    [
      { text: "", picks: [] },
      { text: "and soon", picks: [] },
    ],
    "sent",
  ]);
});
