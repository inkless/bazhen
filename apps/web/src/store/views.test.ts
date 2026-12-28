import {
  type GoneReason,
  VIEW_SUBS_PER_SOCKET,
  type ViewBody,
  type ViewOp,
  applyView,
  viewApplyCases,
} from "@bazhen/protocol/web";
import {
  type Arbitrary,
  array,
  check,
  constantFrom,
  dictionary,
  nat,
  property,
  record,
  uniqueArray,
} from "fast-check";
import { describe, expect, it } from "vitest";
import type { Client, ViewFrame, ViewRequest } from "../client/client.ts";
import {
  FIRST_REOPEN_MS,
  KEPT_FOR_MS,
  LAST_REOPEN_MS,
  type StoresEnv,
  VIEWS_KEPT,
  type Topic,
  type Row,
  type ViewStores,
  createViewStores,
  keyOf,
  topics,
  viewRef,
} from "./views.ts";

type Sent = ({ type: "open" } & ViewRequest) | { type: "close"; sub: number };

function listen<T>(set: Set<T>) {
  return (listener: T) => {
    set.add(listener);
    return () => {
      set.delete(listener);
    };
  };
}

/** A client with no daemon: it records what the stores send, and hands them the frames a test makes. */
function fakeClient() {
  const sent: Sent[] = [];
  const frames = new Set<(frame: ViewFrame) => void>();
  const ups = new Set<() => void>();
  const downs = new Set<() => void>();
  const unpaireds = new Set<() => void>();
  const paireds = new Set<() => void>();
  const client: Client = {
    get: () => Promise.reject(new Error("the stores ask no request")),
    file: () => Promise.reject(new Error("the stores ask no request")),
    act: () => Promise.reject(new Error("the stores ask no request")),
    ticket: () => Promise.reject(new Error("the stores ask no request")),
    pair: () => Promise.resolve(),
    newKey: () => "key",
    open: (request) => sent.push({ type: "open", ...request }),
    close: (sub) => sent.push({ type: "close", sub }),
    onFrame: listen(frames),
    onUp: listen(ups),
    onDown: listen(downs),
    onUnpaired: listen(unpaireds),
    onPaired: listen(paireds),
    onAnotherBuild: () => () => undefined,
    onNewPage: () => () => undefined,
    onChecked: () => () => undefined,
    onServed: () => () => undefined,
    onComputer: () => () => undefined,
    checkPairing: () => undefined,
    tryNow: () => undefined,
    isUp: () => true,
    start: () => undefined,
    stop: () => undefined,
  };
  const timers = new Map<number, { at: number; run: () => void }>();
  let clock = 0;
  let nextTimer = 0;
  const logged: string[] = [];
  const env: StoresEnv = {
    setTimeout: (run, ms) => {
      timers.set(++nextTimer, { at: clock + ms, run });
      return nextTimer;
    },
    clearTimeout: (timer) => timers.delete(timer),
    log: (message) => logged.push(message),
  };
  /** The latest open the stores sent for `sub`. */
  const opened = (sub: number) => {
    const open = sent.findLast((s) => s.type === "open" && s.sub === sub);
    if (open?.type !== "open") throw new Error(`no open of ${sub}`);
    return open;
  };
  const tell = (frame: ViewFrame) => {
    for (const listener of frames) listener(frame);
  };
  return {
    client,
    env,
    sent,
    logged,
    opened,
    /** Sends `body` whole for `sub`'s latest open. */
    view: (sub: number, body: ViewBody) =>
      tell({ type: "view", sub, gen: opened(sub).gen, at: 1, body }),
    /** Sends `ops` for `sub`'s latest open, or for `gen` when given. */
    changes: (sub: number, ops: ViewOp[], gen = opened(sub).gen) =>
      tell({ type: "changes", sub, gen, at: 2, ops }),
    tell,
    gone: (sub: number, reason: GoneReason) =>
      tell({ type: "gone", sub, gen: opened(sub).gen, reason }),
    /** How many times the stores opened `sub`. */
    opens: (sub: number) => sent.filter((s) => s.type === "open" && s.sub === sub).length,
    /** How many timers the stores wait on. */
    waits: () => timers.size,
    /** How many listeners the stores hold on the client. */
    listeners: () => frames.size + ups.size + downs.size + unpaireds.size + paireds.size,
    up: () => ups.forEach((listener) => listener()),
    down: () => downs.forEach((listener) => listener()),
    unpair: () => unpaireds.forEach((listener) => listener()),
    pair: () => paireds.forEach((listener) => listener()),
    advance: (ms: number) => {
      clock += ms;
      for (const [id, timer] of timers) {
        if (timer.at > clock) continue;
        timers.delete(id);
        timer.run();
      }
    },
  };
}

/** How long `sub` waited to be opened again, in steps of half the first wait. */
function reopenedAfter(fake: ReturnType<typeof fakeClient>, sub: number): number {
  const opens = fake.opens(sub);
  let waited = 0;
  while (fake.opens(sub) === opens && waited < LAST_REOPEN_MS * 2) {
    fake.advance(FIRST_REOPEN_MS / 2);
    waited += FIRST_REOPEN_MS / 2;
  }
  return waited;
}

const BODY: ViewBody = {
  fields: { count: 2, title: { text: "Needs you" } },
  lists: {
    items: [
      { id: "a", text: "first" },
      { id: "b", text: "second" },
    ],
    done: [],
  },
};

const noop = () => undefined;
const NEEDS = viewRef("needs_you", {});
const V = viewRef("v", {});

/** What a store holds of a view the daemon closed for `reason`. */
function goneFor(reason: GoneReason) {
  const fake = fakeClient();
  const stores = createViewStores(fake.client, fake.env);
  stores.watch(NEEDS, topics.body, noop);
  fake.gone(1, reason);
  return stores.body(NEEDS);
}

describe("createViewStores", () => {
  it("opens one subscription for a view's readers, whatever the order of its args, and closes it after the last", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    const first = stores.watch(viewRef("agent", { id: "x", deep: true }), topics.body, noop);
    const second = stores.watch(viewRef("agent", { deep: true, id: "x" }), topics.body, noop);
    const other = stores.watch(viewRef("agent", { id: "y" }), topics.body, noop);
    first();
    first();
    const whileHeld = fake.sent.length;
    second();
    other();
    expect([whileHeld, fake.sent]).toEqual([
      2,
      [
        { type: "open", sub: 1, gen: 1, view: "agent", args: { id: "x", deep: true } },
        { type: "open", sub: 2, gen: 1, view: "agent", args: { id: "y" } },
        { type: "close", sub: 1 },
        { type: "close", sub: 2 },
      ],
    ]);
  });

  it("keys args by their content, sorting the keys of every object in them", () => {
    expect([
      keyOf("v", { b: 1, a: { d: [{ f: 1, e: 2 }], c: null } }),
      keyOf("v", { a: { c: null, d: [{ e: 2, f: 1 }] }, b: 1 }),
      keyOf("w", { a: { c: null, d: [{ e: 2, f: 1 }] }, b: 1 }),
    ]).toEqual([
      '["v",{"a":{"c":null,"d":[{"e":2,"f":1}]},"b":1}]',
      '["v",{"a":{"c":null,"d":[{"e":2,"f":1}]},"b":1}]',
      '["w",{"a":{"c":null,"d":[{"e":2,"f":1}]},"b":1}]',
    ]);
  });

  it("holds the body as loading, then ready; stale while the socket is down; whole again once up", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    stores.watch(NEEDS, topics.body, noop);
    const states = [stores.body(NEEDS)];
    fake.view(1, BODY);
    states.push(stores.body(NEEDS));
    fake.down();
    states.push(stores.body(NEEDS));
    fake.up();
    const reopened = fake.opened(1).gen;
    fake.view(1, { fields: { count: 0 }, lists: {} });
    states.push(stores.body(NEEDS));
    expect([reopened, states]).toEqual([
      2,
      [
        { status: "loading" },
        { status: "ready", data: BODY, stale: false },
        { status: "ready", data: BODY, stale: true },
        { status: "ready", data: { fields: { count: 0 }, lists: {} }, stale: false },
      ],
    ]);
  });

  it("answers the event a view was read at, null before it comes, moved by each change", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    stores.watch(NEEDS, topics.body, noop);
    const read = [stores.at(NEEDS)];
    fake.view(1, BODY);
    read.push(stores.at(NEEDS));
    fake.changes(1, [{ op: "set", field: "count", value: 9 }]);
    read.push(stores.at(NEEDS));
    expect(read).toEqual([null, 1, 2]);
  });

  it("drops a frame of a generation but the latest", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    stores.watch(NEEDS, topics.body, noop);
    fake.view(1, BODY);
    fake.up();
    fake.changes(1, [{ op: "set", field: "count", value: 9 }], 1);
    fake.tell({ type: "view", sub: 1, gen: 1, at: 3, body: { fields: {}, lists: {} } });
    fake.tell({ type: "gone", sub: 1, gen: 1, reason: "not_found" });
    expect(stores.body(NEEDS)).toEqual({ status: "ready", data: BODY, stale: false });
  });

  it("wakes only the readers of what a change touched, and keeps the rest the same objects", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    const woke: string[] = [];
    const watch = (name: string, topic: Topic) => stores.watch(NEEDS, topic, () => woke.push(name));
    watch("body", topics.body);
    watch("count", topics.field("count"));
    watch("title", topics.field("title"));
    watch("a", topics.row("items", "a"));
    watch("b", topics.row("items", "b"));
    watch("items", topics.order("items"));
    watch("done", topics.order("done"));
    fake.view(1, BODY);
    const before = {
      title: stores.field(NEEDS, "title"),
      a: stores.row(NEEDS, "items", "a"),
      done: stores.order(NEEDS, "done"),
    };
    woke.length = 0;
    fake.changes(1, [
      { op: "set", field: "count", value: 3 },
      { op: "put", list: "items", row: { id: "b", text: "changed" } },
    ]);
    const put = woke.splice(0);
    fake.changes(1, [{ op: "order", list: "items", ids: ["b", "a"] }]);
    const ordered = woke.splice(0);
    fake.changes(1, [{ op: "drop", list: "items", id: "a" }]);
    expect({
      put,
      ordered,
      dropped: woke,
      same: [
        stores.field(NEEDS, "title") === before.title,
        stores.order(NEEDS, "done") === before.done,
      ],
      a: before.a,
      b: stores.row(NEEDS, "items", "b"),
      order: stores.order(NEEDS, "items"),
    }).toEqual({
      put: ["body", "count", "b"],
      ordered: ["body", "items"],
      dropped: ["body", "a", "items"],
      same: [true, true],
      a: { id: "a", text: "first" },
      b: { id: "b", text: "changed" },
      order: ["b"],
    });
  });

  it("opens a view again after a doubling wait, and logs it, when its changes can't be applied or a frame of it can't be read", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    stores.watch(NEEDS, topics.body, noop);
    fake.changes(1, [{ op: "set", field: "count", value: 1 }]);
    const early = reopenedAfter(fake, 1);
    const opens = fake.opens(1);
    Array.from({ length: 50 }, () => fake.tell({ type: "unreadable", sub: 1 }));
    fake.tell({ type: "unreadable", sub: null });
    const unreadable = reopenedAfter(fake, 1);
    fake.advance(LAST_REOPEN_MS * 2);
    const reopened = fake.opens(1) - opens;
    fake.view(1, BODY);
    fake.changes(1, [{ op: "drop", list: "items", id: "nobody" }]);
    expect({
      waits: [early, unreadable],
      reopened,
      refused: stores.body(NEEDS),
      logged: fake.logged.filter((line, at) => fake.logged.indexOf(line) === at),
    }).toEqual({
      waits: [FIRST_REOPEN_MS, FIRST_REOPEN_MS * 2],
      reopened: 1,
      refused: { status: "ready", data: BODY, stale: true },
      logged: [
        "opening the view needs_you again: changes came before the view",
        "opening the view needs_you again: a frame couldn't be read",
        "opening the view needs_you again: its changes couldn't be applied",
      ],
    });
  });

  it("keeps a view's args as they were named, whatever the caller does to them after", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    const args = { id: "x" };
    stores.watch(viewRef("agent", args), topics.body, noop);
    args.id = "y";
    fake.up();
    expect(fake.sent).toEqual([
      { type: "open", sub: 1, gen: 1, view: "agent", args: { id: "x" } },
      { type: "open", sub: 1, gen: 2, view: "agent", args: { id: "x" } },
    ]);
  });

  it("stops hearing the client, and every wait to open a view again, once disposed", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    stores.watch(NEEDS, topics.body, noop);
    fake.view(1, BODY);
    fake.gone(1, "unavailable");
    stores.dispose();
    fake.down();
    fake.up();
    fake.advance(LAST_REOPEN_MS);
    expect([fake.opens(1), fake.listeners()]).toEqual([1, 0]);
  });

  it("closes every open view once disposed, and answers an error for a view watched after", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    const stop = stores.watch(NEEDS, topics.body, noop);
    stores.watch(viewRef("agent", { id: "x" }), topics.body, noop);
    stores.dispose();
    stop();
    const sent = fake.sent.length;
    stores.watch(NEEDS, topics.body, noop);
    expect([fake.sent.slice(2), fake.sent.length - sent, stores.body(NEEDS)]).toEqual([
      [
        { type: "close", sub: 1 },
        { type: "close", sub: 2 },
      ],
      0,
      {
        status: "error",
        error: { code: null, message: "this page's views were closed", retryable: false },
      },
    ]);
  });

  it("wakes a view's readers when disposed, so they read that it was closed", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    const seen: unknown[] = [];
    stores.watch(NEEDS, topics.body, () => seen.push(stores.body(NEEDS).status));
    fake.view(1, BODY);
    seen.length = 0;
    stores.dispose();
    expect(seen).toEqual(["error"]);
  });

  it("starts the wait again from 500 ms once a body comes whole", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    stores.watch(NEEDS, topics.body, noop);
    const waits = Array.from({ length: 3 }, () => {
      fake.gone(1, "unavailable");
      return reopenedAfter(fake, 1);
    });
    fake.view(1, BODY);
    fake.gone(1, "unavailable");
    expect([...waits, reopenedAfter(fake, 1)]).toEqual([500, 1000, 2000, 500]);
  });

  it("keeps doubling the wait while a view's changes can't be applied, whatever bodies come whole", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    stores.watch(NEEDS, topics.body, noop);
    const waits = Array.from({ length: 3 }, () => {
      fake.view(1, BODY);
      fake.changes(1, [{ op: "drop", list: "items", id: "nobody" }]);
      return reopenedAfter(fake, 1);
    });
    expect(waits).toEqual([500, 1000, 2000]);
  });

  it("keeps doubling the wait while a view's frames can't be read, whatever bodies come whole", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    stores.watch(NEEDS, topics.body, noop);
    const waits = Array.from({ length: 3 }, () => {
      fake.view(1, BODY);
      fake.tell({ type: "unreadable", sub: 1 });
      return reopenedAfter(fake, 1);
    });
    expect(waits).toEqual([500, 1000, 2000]);
  });

  it("opens no more views than the socket holds, tells a view past them so, and opens it once another closes", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    const refs = Array.from({ length: VIEW_SUBS_PER_SOCKET + 1 }, (_, n) =>
      viewRef("agent", { n }),
    );
    const stops = refs.map((ref) => stores.watch(ref, topics.body, noop));
    const past = viewRef("agent", { n: VIEW_SUBS_PER_SOCKET });
    const opens = () => fake.sent.filter((s) => s.type === "open").length;
    const held = { opens: opens(), past: stores.body(past) };
    stops[0]?.();
    expect({ held, opens: opens(), past: stores.body(past), last: fake.sent.slice(-2) }).toEqual({
      held: {
        opens: VIEW_SUBS_PER_SOCKET,
        past: {
          status: "error",
          error: {
            code: null,
            message: "this page has more views open than the daemon holds at once",
            retryable: false,
          },
        },
      },
      opens: VIEW_SUBS_PER_SOCKET + 1,
      past: { status: "loading" },
      last: [
        { type: "close", sub: 1 },
        {
          type: "open",
          sub: VIEW_SUBS_PER_SOCKET + 1,
          gen: 1,
          view: "agent",
          args: { n: VIEW_SUBS_PER_SOCKET },
        },
      ],
    });
  });

  it("opens a view waiting for the socket once the daemon ends another for good, and never opens or closes the ended one again", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    const refs = Array.from({ length: VIEW_SUBS_PER_SOCKET + 1 }, (_, n) =>
      viewRef("agent", { n }),
    );
    const stops = refs.map((ref) => stores.watch(ref, topics.body, noop));
    const past = VIEW_SUBS_PER_SOCKET + 1;
    const pastOpens = fake.opens(past);
    fake.gone(1, "not_found");
    const opened = fake.opens(past) - pastOpens;
    const sentAfter = fake.sent.length;
    fake.down();
    fake.up();
    stops[0]?.();
    const ended = fake.sent.slice(sentAfter).filter((s) => s.sub === 1);
    expect({
      opened,
      ended,
      past: stores.body(viewRef("agent", { n: VIEW_SUBS_PER_SOCKET })),
    }).toEqual({
      opened: 1,
      ended: [],
      past: { status: "loading" },
    });
  });

  it("reopens only the views the socket holds once it is up again, and closes only those once disposed", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    for (let n = 0; n <= VIEW_SUBS_PER_SOCKET; n++)
      stores.watch(viewRef("agent", { n }), topics.body, noop);
    const past = VIEW_SUBS_PER_SOCKET + 1;
    fake.down();
    const before = fake.sent.length;
    fake.up();
    const reopened = fake.sent.slice(before);
    stores.dispose();
    const closed = fake.sent.slice(before + reopened.length);
    expect({
      reopened: reopened.length,
      reopenedPast: reopened.some((s) => s.sub === past),
      closed: closed.length,
      closedPast: closed.some((s) => s.sub === past),
    }).toEqual({
      reopened: VIEW_SUBS_PER_SOCKET,
      reopenedPast: false,
      closed: VIEW_SUBS_PER_SOCKET,
      closedPast: false,
    });
  });

  it("opens an unavailable view again after a backoff, and keeps the data of one gone for good as an error", () => {
    const fake = fakeClient();
    const stores = createViewStores(fake.client, fake.env);
    stores.watch(NEEDS, topics.body, noop);
    stores.watch(viewRef("agent", { id: "x" }), topics.body, noop);
    fake.view(2, BODY);
    const waits = Array.from({ length: 7 }, () => {
      fake.gone(1, "unavailable");
      return reopenedAfter(fake, 1);
    });
    const unavailable = stores.body(NEEDS);
    fake.view(1, BODY);
    fake.changes(1, [{ op: "set", field: "count", value: 5 }]);
    fake.gone(1, "unavailable");
    const afterAChange = reopenedAfter(fake, 1);
    fake.gone(2, "not_found");
    const opensOfAgent = fake.opens(2);
    fake.advance(LAST_REOPEN_MS * 2);
    expect({
      waits,
      unavailable,
      afterAChange,
      agent: stores.body(viewRef("agent", { id: "x" })),
      reopened: fake.opens(2) - opensOfAgent,
    }).toEqual({
      waits: [500, 1000, 2000, 4000, 8000, 16000, LAST_REOPEN_MS],
      unavailable: {
        status: "error",
        error: { code: null, message: "the daemon can't build this view now", retryable: true },
      },
      afterAChange: FIRST_REOPEN_MS,
      agent: {
        status: "error",
        error: {
          code: "not_found",
          message: "what this view shows no longer exists",
          retryable: false,
        },
        data: BODY,
      },
      reopened: 0,
    });
  });

  it("gives the daemon's code for a view that names nothing, and none for one gone otherwise", () => {
    expect([goneFor("not_found"), goneFor("bad_args"), goneFor("too_large")]).toMatchObject([
      { error: { code: "not_found" } },
      { error: { code: "invalid_request" } },
      { error: { code: null } },
    ]);
  });
});

/** Whether two bodies hold the same, whatever the order of their keys. */
function same(a: ViewBody, b: ViewBody): boolean {
  const sorted = (value: unknown): unknown =>
    Array.isArray(value)
      ? value.map(sorted)
      : typeof value === "object" && value !== null
        ? Object.entries(value)
            .toSorted(([x], [y]) => (x < y ? -1 : 1))
            .map(([k, v]) => [k, sorted(v)])
        : value;
  return JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));
}

const idOf = (row: Row) => (typeof row.id === "string" ? row.id : "");

/**
 * Whether the stores hold `body`, and an index of it: each list's order is its ids, and each id
 * finds the very row the body holds, or none; a list the body doesn't hold has neither.
 */
function holds(
  stores: ViewStores,
  body: ViewBody,
  lists: ReadonlySet<string>,
  ids: ReadonlySet<string>,
): boolean {
  const held = stores.body(V);
  return (
    held.status === "ready" &&
    same(held.data, body) &&
    [...lists].every((list) => {
      const rows = held.data.lists[list];
      const order = stores.order(V, list);
      return (
        JSON.stringify(order) === JSON.stringify(rows?.map(idOf)) &&
        [...ids].every((id) => stores.row(V, list, id) === rows?.find((row) => idOf(row) === id))
      );
    })
  );
}

/** Every list and every id `body` and `ops` name. */
function named(body: ViewBody, ops: readonly ViewOp[]) {
  const lists = [
    ...Object.keys(body.lists),
    ...ops.flatMap((op) => ("list" in op ? [op.list] : [])),
  ];
  const ids = [
    ...Object.values(body.lists).flatMap((rows) => rows.map(idOf)),
    ...ops.flatMap((op) =>
      op.op === "put"
        ? [idOf(op.row)]
        : op.op === "drop"
          ? [op.id]
          : op.op === "order"
            ? op.ids
            : [],
    ),
  ];
  return { lists, ids };
}

/** The rows of `body` that `ops` neither put, dropped, nor listed or unlisted the list of. */
function untouched(body: ViewBody, ops: readonly ViewOp[]): [string, Row][] {
  const lists = new Set<string>();
  const ids = new Set<string>();
  for (const op of ops) {
    if (op.op === "list" || op.op === "unlist") lists.add(op.list);
    if (op.op === "put") ids.add(`${op.list}/${idOf(op.row)}`);
    if (op.op === "drop") ids.add(`${op.list}/${op.id}`);
  }
  return Object.entries(body.lists)
    .filter(([list]) => !lists.has(list))
    .flatMap(([list, rows]) =>
      rows
        .filter((row) => !ids.has(`${list}/${idOf(row)}`))
        .map((row): [string, Row] => [list, row]),
    );
}

/**
 * Whether the stores, sent `before` whole and then each batch of ops, hold what the daemon's
 * applier makes of them, keeping each row the ops didn't touch; or, when the applier refuses a
 * batch, hold the body as stale and open the view again after the wait.
 */
function follows(before: ViewBody, batches: readonly (readonly ViewOp[])[]): boolean {
  const fake = fakeClient();
  const stores = createViewStores(fake.client, fake.env);
  stores.watch(V, topics.body, noop);
  fake.view(1, before);
  const all = named(before, batches.flat());
  const lists = new Set([...LISTS, ...all.lists]);
  const ids = new Set([...IDS, ...all.ids]);
  let held = before;
  for (const ops of batches) {
    let after: ViewBody;
    try {
      after = applyView(held, ops);
    } catch {
      const opens = fake.opens(1);
      fake.changes(1, [...ops]);
      const stale = stores.body(V);
      fake.advance(FIRST_REOPEN_MS);
      return stale.status === "ready" && stale.stale && fake.opens(1) === opens + 1;
    }
    const kept = untouched(held, ops);
    fake.changes(1, [...ops]);
    if (!holds(stores, after, lists, ids)) return false;
    if (!kept.every(([list, row]) => stores.row(V, list, idOf(row)) === row)) return false;
    held = after;
  }
  return true;
}

/**
 * What a random change means to do, made a change of the body it's applied to by `realize`: `at`
 * picks among what the body holds, so most changes apply.
 */
interface Intent {
  op: ViewOp["op"];
  at: number;
  value: number;
}

/** The op `intent` means against `body`. */
function realize(body: ViewBody, { op, at, value }: Intent): ViewOp {
  const pick = <T>(items: readonly T[], fallback: T) =>
    items[at % Math.max(items.length, 1)] ?? fallback;
  const held = Object.keys(body.lists);
  const list = pick(held, LISTS[0] ?? "a");
  const ids = (body.lists[list] ?? []).map(idOf);
  const field = pick(FIELDS, "x");
  const turn = at % Math.max(ids.length, 1);
  const make: Record<ViewOp["op"], () => ViewOp> = {
    set: () => ({ op: "set", field, value }),
    unset: () => ({ op: "unset", field: pick(Object.keys(body.fields), field) }),
    list: () => ({
      op: "list",
      list: pick(
        LISTS.filter((l) => !held.includes(l)),
        list,
      ),
    }),
    unlist: () => ({ op: "unlist", list }),
    put: () => ({
      op: "put",
      list,
      row: { id: pick([...ids, ...IDS.filter((id) => !ids.includes(id))], "1"), v: value },
    }),
    drop: () => ({ op: "drop", list, id: pick(ids, "1") }),
    order: () => ({ op: "order", list, ids: [...ids.slice(turn), ...ids.slice(0, turn)] }),
  };
  return make[op]();
}

/** The batches `intents` mean, each realized against the body the batches before it made. */
function realizeAll(before: ViewBody, intents: readonly (readonly Intent[])[]): ViewOp[][] {
  let body = before;
  return intents.map((batch) => {
    const ops = batch.map((intent) => {
      const op = realize(body, intent);
      try {
        body = applyView(body, [op]);
      } catch {
        // The body stays as it was: the batch holding this op is refused whole.
      }
      return op;
    });
    return ops;
  });
}

const LISTS = ["a", "b", "c"];
const IDS = ["1", "2", "3"];
const FIELDS = ["x", "y"];
const aRow = record({ id: constantFrom(...IDS), v: nat({ max: 3 }) });
const aBody: Arbitrary<ViewBody> = record({
  fields: dictionary(constantFrom(...FIELDS), nat({ max: 3 })),
  lists: dictionary(
    constantFrom(...LISTS),
    uniqueArray(aRow, { selector: (r) => r.id, maxLength: 3 }),
  ),
});
const anIntent: Arbitrary<Intent> = record({
  op: constantFrom("set", "unset", "list", "unlist", "put", "drop", "order"),
  at: nat({ max: 5 }),
  value: nat({ max: 3 }),
});

describe("createViewStores' index", () => {
  it("stays the body's index, keeping every row no change touched, over the applier's own cases and random changes", () => {
    const cases = viewApplyCases();
    const disagree = [...cases.named, ...cases.drawn].filter(
      ({ before, ops }) => !follows(before, [ops]),
    );
    const run = check(
      property(
        aBody,
        array(array(anIntent, { minLength: 1, maxLength: 4 }), { maxLength: 8 }),
        (before, intents) => follows(before, realizeAll(before, intents)),
      ),
    );
    expect([disagree.map((c) => c.name), run.counterexample]).toEqual([[], null]);
  });
});

const nth = (n: number) => viewRef("agent", { id: `a${n}` });

/** Stores whose readers come and go: `visit` reads a view, and leaves it to be kept. */
function visited() {
  const fake = fakeClient();
  const stores = createViewStores(fake.client, fake.env);
  const read = (n: number) => stores.watch(nth(n), topics.body, noop);
  const leave = async (n: number, stop: () => void) => {
    stores.keep(nth(n));
    stop();
    await Promise.resolve();
  };
  const visit = (n: number) => leave(n, read(n));
  const closed = () => fake.sent.flatMap((s) => (s.type === "close" ? [s.sub] : []));
  return { fake, stores, read, leave, visit, closed };
}

describe("the views kept once their readers left", () => {
  it("follow what changes, for a reader that comes back", async () => {
    const { fake, stores, visit } = visited();
    await visit(1);
    fake.view(1, BODY);
    fake.changes(1, [{ op: "set", field: "count", value: 3 }]);
    stores.watch(nth(1), topics.body, noop);
    expect([stores.field(nth(1), "count"), fake.opens(1)]).toEqual([3, 1]);
  });

  it("are the last few, the one left longest ago closed first", async () => {
    const { visit, closed } = visited();
    for (let n = 1; n <= VIEWS_KEPT; n += 1) await visit(n);
    const before = closed();
    await visit(1);
    await visit(VIEWS_KEPT + 1);
    expect([before, closed()]).toEqual([[], [2]]);
  });

  it("don't close the one read next to make room", async () => {
    const { fake, read, visit, leave, closed } = visited();
    for (let n = 1; n <= VIEWS_KEPT; n += 1) await visit(n);
    const stop = read(VIEWS_KEPT + 1);
    const left = leave(VIEWS_KEPT + 1, stop);
    read(1);
    await left;
    expect([closed(), fake.opens(1)]).toEqual([[], 1]);
  });

  it("close after a while, but not under a reader", async () => {
    const { fake, visit, read, closed } = visited();
    await visit(1);
    await visit(2);
    read(2);
    fake.advance(KEPT_FOR_MS - 1);
    const before = closed();
    fake.advance(1);
    expect([before, closed()]).toEqual([[], [1]]);
  });

  it("have their time over again each time a reader leaves", async () => {
    const { fake, visit, closed } = visited();
    await visit(1);
    fake.advance(KEPT_FOR_MS - 1);
    await visit(1);
    fake.advance(KEPT_FOR_MS - 1);
    expect(closed()).toEqual([]);
  });

  it("are none the daemon ended, so that one read again is asked for again", async () => {
    const { fake, stores, visit, read, leave } = visited();
    await visit(1);
    fake.gone(1, "not_found");
    const stop = read(2);
    fake.gone(2, "not_found");
    await leave(2, stop);
    expect([stores.body(nth(1)).status, stores.body(nth(2)).status]).toEqual([
      "loading",
      "loading",
    ]);
  });

  it("are none while the daemon refuses this browser", async () => {
    const { fake, read, visit, leave, closed } = visited();
    await visit(1);
    const stop = read(2);
    fake.unpair();
    await leave(2, stop);
    const refused = closed();
    fake.pair();
    await visit(3);
    expect([refused, closed()]).toEqual([
      [1, 2],
      [1, 2],
    ]);
  });

  it("close with the stores, leaving no timer", async () => {
    const { fake, stores, visit, closed } = visited();
    await visit(1);
    stores.dispose();
    expect([closed(), fake.waits()]).toEqual([[1], 0]);
  });
});
