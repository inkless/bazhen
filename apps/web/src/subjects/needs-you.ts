import {
  AnswerAttentionResponse,
  type ApprovalDecision,
  DismissAttentionResponse,
  DismissNoticeResponse,
  NeedRow,
  ReopenNeedResponse,
  ReplyAttentionResponse,
  ResendAttentionResponse,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo, useSyncExternalStore } from "react";
import type { Async } from "../store/async.ts";
import { type Stores, useStores, useView } from "../store/hooks.ts";
import { type Row, type ViewRef, topics, viewRef } from "../store/views.ts";

export type { NeedRow };

/** What needs the person: the open rows, the closed ones asked for, and how many are closed. */
export interface NeedsYou {
  readonly closedCount: number;
  readonly open: readonly NeedRow[];
  readonly closed: readonly NeedRow[];
}

const VIEW = "needs_you";
const LISTS = ["open", "closed"] as const;

type Read = (raw: Row) => NeedRow | null;

const readers = new WeakMap<Stores, Read>();

/**
 * How the app of `stores` reads each row the daemon sent, once: a row no change touched stays the
 * same object. A row this build can't read, of a kind from another build say, is logged to that
 * app's log once and left out. The log names the row's id and where it failed, never what it
 * holds: a human typed its summary. Each app keeps its own, so none holds rows for another.
 */
function readerOf(stores: Stores): Read {
  const held = readers.get(stores);
  if (held !== undefined) return held;
  const read = new WeakMap<Row, NeedRow | null>();
  const reader: Read = (raw) => {
    const known = read.get(raw);
    if (known !== undefined) return known;
    const parsed = NeedRow.safeParse(raw);
    const row = parsed.success ? parsed.data : null;
    if (!parsed.success)
      stores.log("a row of needs_you couldn't be read; it's left out", {
        id: typeof raw.id === "string" ? raw.id : undefined,
        issues: parsed.error.issues.map(({ path, code }) => ({ path, code })),
      });
    read.set(raw, row);
    return row;
  };
  readers.set(stores, reader);
  return reader;
}

function needsYou(body: ViewBody, read: Read): NeedsYou {
  const count = body.fields.closedCount;
  const rows = (list: string) => (body.lists[list] ?? []).flatMap((raw) => read(raw) ?? []);
  return {
    closedCount: typeof count === "number" ? count : 0,
    open: rows("open"),
    closed: rows("closed"),
  };
}

/** The view, for `closed` closed rows besides every open one. */
function useNeedsYouRef(closed: number): ViewRef {
  return useMemo(() => viewRef(VIEW, { closed }), [closed]);
}

/** What needs the person, rendering again on each change; its rows keep their identity. */
export function useNeedsYou(closed = 0): Async<NeedsYou> {
  const read = readerOf(useStores());
  const select = useCallback((body: ViewBody) => needsYou(body, read), [read]);
  return useView(useNeedsYouRef(closed), select);
}

/**
 * One row by its id, open or closed, rendering again only when a change touches it. `closed` is
 * what the list beside it was opened with, so both read the one view and the row is found among
 * its closed rows too.
 */
export function useNeedRow(id: string, closed: number): NeedRow | undefined {
  const ref = useNeedsYouRef(closed);
  const stores = useStores();
  const { views } = stores;
  const subscribe = useCallback(
    (wake: () => void) => {
      const stops = LISTS.map((list) => views.watch(ref, topics.row(list, id), wake));
      return () => {
        for (const stop of stops) stop();
      };
    },
    [views, ref, id],
  );
  const raw = useSyncExternalStore(subscribe, () =>
    LISTS.map((list) => views.row(ref, list, id)).find((row) => row !== undefined),
  );
  return raw === undefined ? undefined : (readerOf(stores)(raw) ?? undefined);
}

/**
 * What the person can do to a row. Each posts once, under a key of its own unless given the key
 * of an earlier try, and rejects with a ProblemError; nothing changes here until the view does.
 * A screen that may try again takes a key from `newKey` first, and passes it to each try.
 */
export interface NeedActions {
  newKey(): string;
  answer(id: string, decision: ApprovalDecision, key?: string): Promise<void>;
  reply(id: string, body: string, key?: string): Promise<void>;
  resend(id: string, key?: string): Promise<void>;
  dismiss(id: string, key?: string): Promise<void>;
  dismissNotice(id: string, key?: string): Promise<void>;
  /** Opens again a closed row its viewer may, as `reopenable` says: one the human dismissed. */
  reopen(id: string, key?: string): Promise<void>;
}

export function useNeedActions(): NeedActions {
  const { client } = useStores();
  return useMemo(() => {
    const post = async (
      path: string,
      body: object,
      key: string | undefined,
      schema: { parse(data: unknown): unknown },
    ) => {
      await client.act(path, body, key ?? client.newKey(), schema);
    };
    const attention = (id: string, verb: string) =>
      `/v1/attention/${encodeURIComponent(id)}/${verb}`;
    return {
      newKey: () => client.newKey(),
      answer: (id, decision, key) =>
        post(attention(id, "answer"), { decision }, key, AnswerAttentionResponse),
      reply: (id, body, key) => post(attention(id, "reply"), { body }, key, ReplyAttentionResponse),
      resend: (id, key) => post(attention(id, "resend"), {}, key, ResendAttentionResponse),
      dismiss: (id, key) => post(attention(id, "dismiss"), {}, key, DismissAttentionResponse),
      dismissNotice: (id, key) =>
        post(`/v1/notices/${encodeURIComponent(id)}/dismiss`, {}, key, DismissNoticeResponse),
      reopen: (id, key) =>
        post(`/v1/needs/${encodeURIComponent(id)}/reopen`, {}, key, ReopenNeedResponse),
    };
  }, [client]);
}
