import {
  type ErrorCode,
  type GoneReason,
  VIEW_SUBS_PER_SOCKET,
  ViewApplyError,
  type ViewBody,
  type ViewOp,
  applyView,
} from "@bazhen/protocol/web";
import type { Client, ViewFrame } from "../client/client.ts";
import type { Problem } from "../client/problem.ts";
import type { Async } from "./async.ts";

/** A row of a view's list. */
export type Row = ViewBody["lists"][string][number];

/** What the stores reach outside the client: timers for a backoff, and a log. */
export interface StoresEnv {
  setTimeout(run: () => void, ms: number): number;
  clearTimeout(timer: number): void;
  log(message: string, detail?: unknown): void;
}

/**
 * What a reader of a view waits on: the whole body, one field, one row of a list, or a list's
 * order. Made by `topics`.
 */
export type Topic =
  | "body"
  | `field\u0000${string}`
  | `row\u0000${string}\u0000${string}`
  | `order\u0000${string}`;

/** The topics a reader may wait on. Only the readers of what a change touched wake. */
export const topics = {
  /** Every change, and the view's status: loading, ready, stale, failed. */
  body: "body" as const,
  field: (name: string): Topic => `field\u0000${name}`,
  row: (list: string, id: string): Topic => `row\u0000${list}\u0000${id}`,
  order: (list: string): Topic => `order\u0000${list}`,
};

/**
 * A view and its args, as a reader names them: the args are copied, so a caller's later change
 * to them changes nothing, and keyed once. Made by `viewRef`.
 */
export interface ViewRef {
  readonly view: string;
  readonly args: Args;
  readonly key: string;
}

/**
 * One open view per (view, args), shared by every reader of it. The body comes whole when the
 * view opens, and again after each reconnect, so every row changes identity then.
 */
export interface ViewStores {
  /**
   * Holds the view open while `listener` waits on `topic`, opening it for the first reader;
   * answers the function that stops waiting, which closes it after the last.
   */
  watch(ref: ViewRef, topic: Topic, listener: () => void): () => void;
  /**
   * Holds the view open for a while after its reader leaves, so that it is up to date if one comes
   * back; the last `VIEWS_KEPT` are, but none the daemon ended, nor any once it refuses this browser.
   */
  keep(ref: ViewRef): void;
  /** The view's body as an `Async`: the same object until the view changes. */
  body(ref: ViewRef): Async<ViewBody>;
  /** The event the view's body was read at, null before one comes; lower than before once the
   * daemon's store is another. */
  at(ref: ViewRef): number | null;
  /** A field's value, the same object until a change sets it. */
  field(ref: ViewRef, name: string): unknown;
  /** A row by its id, the same object until a change puts or drops it; found without a search. */
  row(ref: ViewRef, list: string, id: string): Row | undefined;
  /** A list's ids in order, the same array until a change orders, adds or removes one. */
  order(ref: ViewRef, list: string): readonly string[] | undefined;
  /**
   * Closes every open view, stops listening to the client and stops every wait to open a view
   * again. A view watched after answers an error, not loading.
   */
  dispose(): void;
}

export type Args = Readonly<Record<string, unknown>>;

/**
 * The first wait before a view that failed is opened again, doubling to the last; it starts again
 * from the first once a change of the view applies, or a body comes whole but for one whose
 * changes failed.
 */
export const FIRST_REOPEN_MS = 500;
export const LAST_REOPEN_MS = 30_000;
/**
 * How many views stay open once their readers left: those of more agents than a person goes round,
 * each with its own, its tasks', its task's and the names on that.
 */
export const VIEWS_KEPT = 40;
/** How long one does, as long as a hidden terminal keeps its stream. */
export const KEPT_FOR_MS = 5 * 60_000;

const LOADING: Async<ViewBody> = { status: "loading" };
const DISPOSED: Async<ViewBody> = {
  status: "error",
  error: { code: null, message: "this page's views were closed", retryable: false },
};
const NO_IDS: readonly string[] = [];
const PAST_THE_SOCKET: Problem = {
  code: null,
  message: "this page has more views open than the daemon holds at once",
  retryable: false,
};

/** The daemon's codes for a view that names nothing, which a screen may say in its own words. */
const GONE_CODES: Partial<Record<GoneReason, ErrorCode>> = {
  bad_args: "invalid_request",
  not_found: "not_found",
};

/** Why the daemon closed a view, as the person reads it. */
const GONE: Record<GoneReason, string> = {
  unknown_view: "this daemon has no such view; it may be another build",
  bad_args: "the daemon doesn't take this view's arguments",
  not_found: "what this view shows no longer exists",
  unavailable: "the daemon can't build this view now",
  too_large: "this view is too large for the daemon to send",
};

interface Entry {
  readonly ref: ViewRef;
  readonly sub: number;
  /**
   * Where the view stands on the socket, which holds `VIEW_SUBS_PER_SOCKET`: open; waiting, first
   * come first served, for another to close; or ended for good by the daemon, which freed it.
   */
  place: "open" | "waiting" | "ended";
  gen: number;
  readers: number;
  body: ViewBody | null;
  /** The event `body` was read at. */
  at: number | null;
  stale: boolean;
  problem: Problem | null;
  snapshot: Async<ViewBody>;
  /** Each list's rows by id, beside the body. */
  rows: Map<string, Map<string, Row>>;
  /** Each list's ids in order. */
  ids: Map<string, readonly string[]>;
  listeners: Map<Topic, Set<() => void>>;
  reopen: number | null;
  wait: number;
  /**
   * Whether the view was last opened again because its changes couldn't be applied or a frame
   * couldn't be read: then a body that comes whole isn't proof the view works, and the wait
   * isn't started again.
   */
  changesFailed: boolean;
}

/**
 * A key for `args` that two equal objects share whatever the order of their keys: JSON with each
 * object's keys sorted.
 */
export function keyOf(view: string, args: Args): string {
  const sorted = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(sorted);
    if (typeof value !== "object" || value === null) return value;
    return Object.fromEntries(
      Object.entries(value)
        .toSorted(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([k, v]) => [k, sorted(v)]),
    );
  };
  return JSON.stringify([view, sorted(args)]);
}

/** Names `view` with `args`, which must be JSON: a function or a symbol in them throws. */
export function viewRef(view: string, args: Args): ViewRef {
  return { view, args: structuredClone(args), key: keyOf(view, args) };
}

const idOf = (row: Row): string => (typeof row.id === "string" ? row.id : "");

/** Each list's rows by id and its ids in order, read from `body`. */
function indexOf(body: ViewBody, lists: Iterable<string>) {
  const rows = new Map<string, Map<string, Row>>();
  const ids = new Map<string, readonly string[]>();
  for (const list of lists) {
    const held = body.lists[list];
    if (held === undefined) continue;
    rows.set(list, new Map(held.map((row) => [idOf(row), row])));
    ids.set(list, held.map(idOf));
  }
  return { rows, ids };
}

/**
 * Brings `entry`'s index from the body `ops` were applied to up to `after`, and answers the
 * topics they touched. A put or a drop changes one entry of the index; a list, an unlist or an
 * order rebuilds that list's.
 */
function reindex(entry: Entry, ops: readonly ViewOp[], after: ViewBody): Set<Topic> {
  const touched = new Set<Topic>([topics.body]);
  const rebuilt = new Set<string>();
  const reordered = new Set<string>();
  for (const op of ops) {
    switch (op.op) {
      case "set":
      case "unset":
        touched.add(topics.field(op.field));
        break;
      case "list":
      case "unlist":
        for (const id of entry.rows.get(op.list)?.keys() ?? [])
          touched.add(topics.row(op.list, id));
        rebuilt.add(op.list);
        reordered.add(op.list);
        break;
      case "order":
        reordered.add(op.list);
        break;
      case "put": {
        const id = idOf(op.row);
        touched.add(topics.row(op.list, id));
        const rows = entry.rows.get(op.list);
        if (rebuilt.has(op.list) || rows === undefined) break;
        if (!rows.has(id)) reordered.add(op.list);
        rows.set(id, op.row);
        break;
      }
      case "drop":
        touched.add(topics.row(op.list, op.id));
        reordered.add(op.list);
        if (!rebuilt.has(op.list)) entry.rows.get(op.list)?.delete(op.id);
        break;
    }
  }
  for (const list of reordered) {
    touched.add(topics.order(list));
    const held = after.lists[list];
    if (held === undefined) entry.ids.delete(list);
    else entry.ids.set(list, held.map(idOf));
  }
  for (const list of rebuilt) {
    const held = after.lists[list];
    if (held === undefined) {
      entry.rows.delete(list);
      continue;
    }
    const rows = new Map(held.map((row) => [idOf(row), row]));
    entry.rows.set(list, rows);
    for (const id of rows.keys()) touched.add(topics.row(list, id));
  }
  return touched;
}

export function createViewStores(client: Client, env: StoresEnv): ViewStores {
  const entries = new Map<string, Entry>();
  const bySub = new Map<number, Entry>();
  let nextSub = 0;
  let onSocket = 0;
  let disposed = false;
  let isRefused = false;
  /** What lets go of each view kept, by its key, the one left longest ago first. */
  const kept = new Map<string, () => void>();

  function wake(entry: Entry, which: Iterable<Topic> | "all"): void {
    const sets =
      which === "all"
        ? [...entry.listeners.values()]
        : [...which].map((t) => entry.listeners.get(t));
    const listeners = new Set(sets.flatMap((set) => [...(set ?? [])]));
    for (const listener of listeners) listener();
  }

  function snap(entry: Entry): void {
    const { body, stale, problem } = entry;
    if (problem !== null) {
      entry.snapshot =
        body === null
          ? { status: "error", error: problem }
          : { status: "error", error: problem, data: body };
    } else {
      entry.snapshot = body === null ? LOADING : { status: "ready", data: body, stale };
    }
  }

  function stopWaiting(entry: Entry): void {
    if (entry.reopen !== null) env.clearTimeout(entry.reopen);
    entry.reopen = null;
  }

  function open(entry: Entry): void {
    stopWaiting(entry);
    entry.gen = (entry.gen + 1) % 2 ** 32;
    const { view, args } = entry.ref;
    client.open({ sub: entry.sub, gen: entry.gen, view, args: { ...args } });
  }

  /**
   * Opens the view again after the wait, which doubles each time. Until then the frames of the
   * generation that failed are dropped.
   */
  function later(entry: Entry): void {
    if (entry.reopen !== null) return;
    entry.gen = (entry.gen + 1) % 2 ** 32;
    entry.reopen = env.setTimeout(() => open(entry), entry.wait);
    entry.wait = Math.min(entry.wait * 2, LAST_REOPEN_MS);
  }

  /** The view's body can't be used: it's stale until the view opens again, after the wait. */
  function again(entry: Entry, why: string, detail?: unknown): void {
    env.log(`opening the view ${entry.ref.view} again: ${why}`, detail);
    later(entry);
    if (entry.body === null || entry.stale) return;
    entry.stale = true;
    snap(entry);
    wake(entry, [topics.body]);
  }

  function whole(entry: Entry, body: ViewBody, at: number): void {
    if (!entry.changesFailed) entry.wait = FIRST_REOPEN_MS;
    entry.body = body;
    entry.at = at;
    entry.stale = false;
    entry.problem = null;
    ({ rows: entry.rows, ids: entry.ids } = indexOf(body, Object.keys(body.lists)));
    snap(entry);
    wake(entry, "all");
  }

  function changed(entry: Entry, ops: readonly ViewOp[], at: number): void {
    if (entry.body === null) {
      again(entry, "changes came before the view");
      return;
    }
    let after: ViewBody;
    try {
      after = applyView(entry.body, ops);
    } catch (err) {
      if (!(err instanceof ViewApplyError)) throw err;
      entry.changesFailed = true;
      again(entry, "its changes couldn't be applied", err);
      return;
    }
    entry.body = after;
    entry.at = at;
    entry.wait = FIRST_REOPEN_MS;
    entry.changesFailed = false;
    const touched = reindex(entry, ops, after);
    snap(entry);
    wake(entry, touched);
  }

  function gone(entry: Entry, reason: GoneReason): void {
    const retryable = reason === "unavailable";
    entry.problem = { code: GONE_CODES[reason] ?? null, message: GONE[reason], retryable };
    snap(entry);
    wake(entry, [topics.body]);
    if (retryable) later(entry);
    else if (entry.place === "open") {
      entry.place = "ended";
      onSocket--;
      admit();
      kept.get(entry.ref.key)?.();
    }
  }

  function heard(frame: ViewFrame): void {
    const entry = frame.sub === null ? undefined : bySub.get(frame.sub);
    if (entry === undefined) return;
    if (frame.type === "unreadable") {
      entry.changesFailed = true;
      again(entry, "a frame couldn't be read");
      return;
    }
    if (frame.gen !== entry.gen) return;
    if (frame.type === "view") whole(entry, frame.body, frame.at);
    else if (frame.type === "changes") changed(entry, frame.ops, frame.at);
    else gone(entry, frame.reason);
  }

  const dropKept = (most: number) => {
    for (const letGo of kept.values()) {
      if (kept.size <= most) return;
      letGo();
    }
  };
  const unlisten = [
    client.onUnpaired(() => {
      isRefused = true;
      dropKept(0);
    }),
    client.onPaired(() => {
      isRefused = false;
    }),
    client.onFrame(heard),
    client.onDown(() => {
      for (const entry of entries.values()) {
        if (entry.body === null || entry.stale) continue;
        entry.stale = true;
        snap(entry);
        wake(entry, [topics.body]);
      }
    }),
    client.onUp(() => {
      for (const entry of entries.values()) if (entry.place === "open") open(entry);
    }),
  ];

  function acquire(ref: ViewRef): Entry {
    const held = entries.get(ref.key);
    if (held !== undefined) return held;
    const entry: Entry = {
      ref,
      sub: ++nextSub,
      place: "waiting",
      gen: 0,
      readers: 0,
      body: null,
      at: null,
      stale: false,
      problem: null,
      snapshot: LOADING,
      rows: new Map(),
      ids: new Map(),
      listeners: new Map(),
      reopen: null,
      wait: FIRST_REOPEN_MS,
      changesFailed: false,
    };
    entries.set(ref.key, entry);
    bySub.set(entry.sub, entry);
    if (onSocket < VIEW_SUBS_PER_SOCKET) {
      hold(entry);
    } else {
      entry.problem = PAST_THE_SOCKET;
      snap(entry);
    }
    return entry;
  }

  function hold(entry: Entry): void {
    onSocket++;
    entry.place = "open";
    open(entry);
  }

  /** Opens the view that has waited longest for the socket, if one waits. */
  function admit(): void {
    for (const next of entries.values()) {
      if (next.place !== "waiting") continue;
      next.problem = null;
      snap(next);
      hold(next);
      wake(next, [topics.body]);
      return;
    }
  }

  function release(entry: Entry): void {
    if (disposed || --entry.readers > 0) return;
    stopWaiting(entry);
    entries.delete(entry.ref.key);
    bySub.delete(entry.sub);
    if (entry.place !== "open") return;
    onSocket--;
    client.close(entry.sub);
    admit();
  }

  function watch(ref: ViewRef, topic: Topic, listener: () => void): () => void {
    if (disposed) return () => undefined;
    const entry = acquire(ref);
    entry.readers++;
    const waiting = entry.listeners.get(topic) ?? new Set();
    entry.listeners.set(topic, waiting);
    waiting.add(listener);
    let stopped = false;
    return () => {
      if (stopped) return;
      stopped = true;
      waiting.delete(listener);
      if (waiting.size === 0) entry.listeners.delete(topic);
      release(entry);
    };
  }

  return {
    watch,
    keep(ref) {
      if (disposed || isRefused || entries.get(ref.key)?.place === "ended") return;
      const stop = watch(ref, topics.body, () => undefined);
      kept.get(ref.key)?.();
      const letGo = () => {
        env.clearTimeout(timer);
        kept.delete(ref.key);
        stop();
      };
      const timer = env.setTimeout(letGo, KEPT_FOR_MS);
      kept.set(ref.key, letGo);
      // Not yet: the one to go may be the one a reader drawn next is about to read.
      queueMicrotask(() => dropKept(VIEWS_KEPT));
    },
    body: (ref) => entries.get(ref.key)?.snapshot ?? (disposed ? DISPOSED : LOADING),
    at: (ref) => entries.get(ref.key)?.at ?? null,
    field: (ref, name) => entries.get(ref.key)?.body?.fields[name],
    row: (ref, list, id) => entries.get(ref.key)?.rows.get(list)?.get(id),
    order: (ref, list) => {
      const entry = entries.get(ref.key);
      if (entry?.body === null || entry === undefined) return undefined;
      return entry.ids.get(list) ?? (list in entry.body.lists ? NO_IDS : undefined);
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      dropKept(0);
      for (const stop of unlisten) stop();
      const held = [...entries.values()];
      for (const entry of held) {
        stopWaiting(entry);
        if (entry.place === "open") client.close(entry.sub);
      }
      entries.clear();
      bySub.clear();
      for (const entry of held) wake(entry, [topics.body]);
    },
  };
}
