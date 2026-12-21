import {
  AnswerAttentionResponse,
  type ApprovalDecision,
  DismissAttentionResponse,
  DismissNoticeResponse,
  NeedRow,
  ReplyAttentionResponse,
  ResendAttentionResponse,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useMemo, useSyncExternalStore } from "react";
import type { Async } from "../store/async.ts";
import { useStores, useView } from "../store/hooks.ts";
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

/** Each row the daemon sent, read once: a row no change touched stays the same object. */
const read = new WeakMap<Row, NeedRow>();

function needRow(raw: Row): NeedRow {
  const held = read.get(raw);
  if (held !== undefined) return held;
  const row = NeedRow.parse(raw);
  read.set(raw, row);
  return row;
}

function needsYou(body: ViewBody): NeedsYou {
  const count = body.fields.closedCount;
  return {
    closedCount: typeof count === "number" ? count : 0,
    open: (body.lists.open ?? []).map(needRow),
    closed: (body.lists.closed ?? []).map(needRow),
  };
}

/** The view, for `closed` closed rows besides every open one. */
function useNeedsYouRef(closed: number): ViewRef {
  return useMemo(() => viewRef(VIEW, { closed }), [closed]);
}

/** What needs the person, rendering again on each change; its rows keep their identity. */
export function useNeedsYou(closed = 0): Async<NeedsYou> {
  return useView(useNeedsYouRef(closed), needsYou);
}

/** One row by its id, open or closed, rendering again only when a change touches it. */
export function useNeedRow(id: string, closed = 0): NeedRow | undefined {
  const ref = useNeedsYouRef(closed);
  const { views } = useStores();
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
  return raw === undefined ? undefined : needRow(raw);
}

/**
 * What the person can do to a row. Each posts once, under a key of its own unless given the key
 * of an earlier try, and rejects with a ProblemError; nothing changes here until the view does.
 */
export interface NeedActions {
  answer(id: string, decision: ApprovalDecision, key?: string): Promise<void>;
  reply(id: string, body: string, key?: string): Promise<void>;
  resend(id: string, key?: string): Promise<void>;
  dismiss(id: string, key?: string): Promise<void>;
  dismissNotice(id: string, key?: string): Promise<void>;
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
      answer: (id, decision, key) =>
        post(attention(id, "answer"), { decision }, key, AnswerAttentionResponse),
      reply: (id, body, key) => post(attention(id, "reply"), { body }, key, ReplyAttentionResponse),
      resend: (id, key) => post(attention(id, "resend"), {}, key, ResendAttentionResponse),
      dismiss: (id, key) => post(attention(id, "dismiss"), {}, key, DismissAttentionResponse),
      dismissNotice: (id, key) =>
        post(`/v1/notices/${encodeURIComponent(id)}/dismiss`, {}, key, DismissNoticeResponse),
    };
  }, [client]);
}
