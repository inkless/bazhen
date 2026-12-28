import { describe, expect, it, vi } from "vitest";
import type { Unpaired } from "../client/pass.ts";
import type { Client } from "../client/client.ts";
import { ProblemError } from "../client/http.ts";
import {
  COMMENTS_KEY,
  type Quoted,
  createComments,
  forgetGone,
  parseComments,
} from "./comments.ts";

/** Lines `first` to `last` of a file, as they are quoted. */
const lines = (first: number, last = first, path = "a.ts"): Quoted => ({
  repository: "/src/lark",
  path,
  first: { side: "additions", line: first },
  last: { side: "additions", line: last },
  quote: ["+one"],
  before: [],
  after: [" two"],
  alike: { nth: 0, of: 1 },
});

/**
 * A device whose storage is a map with room for `room` characters, which another tab writes to, and
 * whose browser can be refused.
 */
function device(room = Infinity) {
  const items = new Map<string, string>();
  const tabs = new Set<(event: { key: string | null }) => void>();
  const refusals = new Set<(why: Unpaired) => void>();
  const open = () =>
    createComments(
      {
        read: (key) => items.get(key) ?? null,
        write(key, value) {
          if (value === null) items.delete(key);
          else if (value.length <= room) items.set(key, value);
        },
      },
      { addEventListener: (_, listener) => tabs.add(listener) },
      {
        onUnpaired: (listener) => {
          refusals.add(listener);
          return () => refusals.delete(listener);
        },
      },
    );
  return {
    items,
    open,
    otherTab: (value: string) => {
      items.set(COMMENTS_KEY, value);
      for (const tell of tabs) tell({ key: COMMENTS_KEY });
    },
    refuse: (why: Unpaired = "removed") => {
      for (const tell of refusals) tell(why);
    },
  };
}

type Store = ReturnType<ReturnType<typeof device>["open"]>;

const texts = (store: Store, agentId = "a") =>
  store.of(agentId).comments.map(({ text, at }) => [text, at.first.line]);

/** Writes a comment on line `line` of agent `a`'s. */
function comment(store: Store, line: number, text: string) {
  store.open("a", lines(line));
  store.write("a", text);
  store.add("a");
}

describe("createComments", () => {
  it("gathers each agent's comments apart, and says so until its watchers stop", () => {
    const store = device().open();
    const wake = vi.fn<() => void>();
    const stop = store.watch(wake);
    comment(store, 4, "why?");
    stop();
    comment(store, 9, "and here?");
    expect([texts(store), texts(store, "b"), wake.mock.calls.length]).toEqual([
      [
        ["why?", 4],
        ["and here?", 9],
      ],
      [],
      3,
    ]);
  });

  it("brings back the comments and the half-written one when the page is loaded again", () => {
    const { open } = device();
    const store = open();
    comment(store, 4, "why?");
    store.open("a", lines(9, 12));
    store.write("a", "half a");
    expect(open().of("a")).toEqual(store.of("a"));
  });

  it("keeps them for this page where the device refuses to", () => {
    const store = createComments(
      { read: () => null, write: () => undefined },
      { addEventListener: () => undefined },
      { onUnpaired: () => () => undefined },
    );
    comment(store, 4, "why?");
    expect([texts(store), store.isKept("a"), store.isKept("b")]).toEqual([
      [["why?", 4]],
      false,
      true,
    ]);
  });

  it("keeps words there was no room for as another tab stores its own", () => {
    const { open, otherTab } = device(600);
    const store = open();
    comment(store, 4, "why?");
    const wasKept = store.isKept("a");
    store.open("a", lines(9));
    store.write("a", "x".repeat(600));
    const other = { id: 1, at: lines(1), text: "theirs" };
    otherTab(JSON.stringify({ b: { comments: [other], draft: null } }));
    expect([
      wasKept,
      store.isKept("a"),
      texts(store),
      store.of("a").draft?.text.length,
      texts(store, "b"),
    ]).toEqual([true, false, [["why?", 4]], 600, [["theirs", 1]]]);
  });

  it("stores them after all once there is room", () => {
    const { open } = device(600);
    const store = open();
    comment(store, 4, "why?");
    store.open("a", lines(9));
    store.write("a", "x".repeat(600));
    store.cancel("a");
    expect([store.isKept("a"), texts(open())]).toEqual([true, [["why?", 4]]]);
  });

  it("moves comments and the one being written to where their lines are, and stores it", () => {
    const { open } = device();
    const store = open();
    comment(store, 4, "why?");
    comment(store, 9, "and here?");
    store.open("a", lines(4));
    store.write("a", "half a");
    store.follow("a", (at) => lines(at.first.line + 2));
    expect([texts(open()), open().of("a").draft]).toEqual([
      [
        ["why?", 6],
        ["and here?", 11],
      ],
      { at: lines(6), text: "half a", editing: null },
    ]);
  });

  it("wakes and stores nothing where no line has moved", () => {
    const { open, items } = device();
    const store = open();
    comment(store, 4, "why?");
    items.clear();
    const wake = vi.fn<() => void>();
    store.watch(wake);
    store.follow("a", (at) => at);
    expect([wake.mock.calls.length, items.size]).toEqual([0, 0]);
  });

  it("keeps half-written words as a comment once other lines are picked", () => {
    const store = device().open();
    store.open("a", lines(4));
    store.write("a", "why?");
    store.open("a", lines(9));
    expect([texts(store), store.of("a").draft]).toEqual([
      [["why?", 4]],
      { at: lines(9), text: "", editing: null },
    ]);
  });

  it("takes half-written words along to the lines they are moved to", () => {
    const store = device().open();
    store.open("a", lines(4));
    store.write("a", "why?");
    store.move("a", lines(4, 6));
    store.add("a");
    expect(store.of("a").comments).toEqual([{ id: 1, at: lines(4, 6), text: "why?" }]);
  });

  it("gathers nothing from a field left blank", () => {
    const store = device().open();
    comment(store, 4, " \n");
    expect(store.of("a")).toEqual({ comments: [], draft: null });
  });

  it("changes a comment in its place, and leaves it as it was when that is cancelled", () => {
    const store = device().open();
    comment(store, 4, "why?");
    comment(store, 9, "and here?");
    store.edit("a", 1);
    store.write("a", "never mind");
    store.cancel("a");
    const cancelled = texts(store);
    store.edit("a", 1);
    store.write("a", "why not?");
    store.add("a");
    expect([cancelled, texts(store), store.of("a").draft]).toEqual([
      [
        ["why?", 4],
        ["and here?", 9],
      ],
      [
        ["why not?", 4],
        ["and here?", 9],
      ],
      null,
    ]);
  });

  it("removes one comment, and numbers a new one apart from those left", () => {
    const store = device().open();
    comment(store, 4, "why?");
    comment(store, 9, "and here?");
    store.remove("a", 1);
    comment(store, 12, "here too");
    expect(store.of("a").comments.map(({ id }) => id)).toEqual([2, 3]);
  });

  it("takes out what was sent, but nothing written or changed since", () => {
    const store = device().open();
    comment(store, 4, "why?");
    comment(store, 9, "and here?");
    const sent = store.of("a").comments;
    store.edit("a", 2);
    store.write("a", "and there?");
    store.add("a");
    comment(store, 12, "here too");
    store.take("a", sent);
    expect(texts(store)).toEqual([
      ["and there?", 9],
      ["here too", 12],
    ]);
  });

  it("forgets an agent's, stored ones too, and no other's", () => {
    const { open } = device();
    const store = open();
    comment(store, 4, "why?");
    store.open("b", lines(1));
    const before = store.agents();
    store.forget("a");
    expect([before, store.agents(), open().agents()]).toEqual([["a", "b"], ["b"], ["b"]]);
  });

  it("shows what another tab gathered", () => {
    const { open, items, otherTab } = device();
    const store = open();
    comment(store, 4, "why?");
    const stored = String(items.get(COMMENTS_KEY));
    store.remove("a", 1);
    otherTab(stored);
    expect(texts(store)).toEqual([["why?", 4]]);
  });

  it.each(["new", "here"] as const)("keeps them for a browser that pairs again: %s", (why) => {
    const { open, refuse } = device();
    const store = open();
    comment(store, 4, "why?");
    refuse(why);
    expect(texts(store)).toEqual([["why?", 4]]);
  });

  it("forgets them all, and the device too, once the daemon refuses this browser", () => {
    const { open, items, refuse } = device();
    const store = open();
    comment(store, 4, "why?");
    refuse();
    expect([texts(store), items.size]).toEqual([[], 0]);
  });
});

describe("parseComments", () => {
  const good = { id: 1, at: lines(4), text: "why?" };

  it.each([
    ["not json", null],
    ["no object", "3"],
    ["no comments", '{"a":{"comments":7}}'],
    ["a comment with no lines", JSON.stringify({ a: { comments: [{ id: 1, text: "x" }] } })],
  ])("reads nothing from %s", (_, stored) => {
    expect([...parseComments(stored)]).toEqual([]);
  });

  it("reads what it can beside what it can't", () => {
    const stored = { a: { comments: [good, { ...good, at: 3 }], draft: { text: "x" } }, b: null };
    expect([...parseComments(JSON.stringify(stored))]).toEqual([
      ["a", { comments: [good], draft: null }],
    ]);
  });
});

/** Why each agent can't be read, by its id; one that isn't among them can. */
const UNREAD = new Map(
  (["not_found", "unavailable"] as const).map((code) => [
    `/v1/views/agent?id=${code}`,
    new ProblemError({ code, message: "No.", retryable: false }),
  ]),
);

const readFrom: Pick<Client, "get">["get"] = async (path, schema) => {
  const why = UNREAD.get(path);
  if (why !== undefined) throw why;
  return schema.parse({});
};

describe("forgetGone", () => {
  it("forgets the comments on an agent the daemon doesn't have, and on none it can't tell of", async () => {
    const store = device().open();
    for (const agentId of ["here", "not_found", "unavailable"]) store.open(agentId, lines(1));
    const ups = new Set<() => void>();
    const stop = forgetGone(store, {
      get: readFrom,
      onUp: (up) => {
        ups.add(up);
        return () => void ups.delete(up);
      },
    });
    const before = store.agents();
    for (const up of ups) up();
    await expect.poll(() => store.agents()).toEqual(["here", "unavailable"]);
    stop();
    expect([before.length, ups.size]).toEqual([3, 0]);
  });
});
