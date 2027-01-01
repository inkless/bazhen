import {
  AnswerAttentionResponse,
  type ApprovalDecision,
  AttentionAction,
  DismissAttentionResponse,
  DismissNoticeResponse,
  NeedRow,
  type QuestionAnswer,
  ReopenNeedResponse,
  NeedsYouFields,
  ReplyAttentionResponse,
  ResendAttentionResponse,
  SwitchApproverResponse,
  TryApproverResponse,
  type ViewBody,
} from "@bazhen/protocol/web";
import { useCallback, useEffect, useMemo, useSyncExternalStore } from "react";
import type { Async } from "../store/async.ts";
import type { HeldRow } from "../store/drafts.ts";
import { useStores, useView, useViewAt } from "../store/hooks.ts";
import { type ViewRef, topics, viewRef } from "../store/views.ts";
import { type Read, fieldsReader, rowReader } from "./rows.ts";

export type { NeedRow, TryApproverResponse };
export {
  type Answered,
  DISMISSED_MS,
  type HeldRow,
  type Outcome,
  UNANSWERED,
} from "../store/drafts.ts";

/** Whether the person's approver is switched on, and the rules it answers by. */
export interface ApproverState {
  readonly isOn: boolean;
  /** Whose rules, on or off; null when the daemon doesn't say. */
  readonly by: NonNullable<NeedsYouFields["approverBy"]> | null;
  /** The harness that answers; Claude Code where the daemon doesn't say, as one that can ask only it. */
  readonly harness: NonNullable<NeedsYouFields["approverHarness"]>;
  /** Why the person's own rules can't be used, in the daemon's words. */
  readonly problem: string | null;
  /** The file the person's own rules go in. */
  readonly file: string;
}

/** What needs the person: the open rows the daemon shows, the closed ones asked for, and how many
 * there are of each. */
export interface NeedsYou {
  /** Every open one, those past the rows in `open` too; the rows' own number when unreadable. */
  readonly openCount: number;
  /** The `openedEvent` of the attention items opened last, shown or not; the rows' own when
   * unreadable. */
  readonly openings: readonly number[];
  /** Null when this build can't read it. */
  readonly closedCount: number | null;
  /** When each request nobody answered became no, of the latest closed. */
  readonly unansweredAt: readonly string[];
  /** Null when this build can't read it: it may be on. */
  readonly approver: ApproverState | null;
  /** The notebook's folder on the daemon's computer; null where the daemon doesn't say. */
  readonly notebook: string | null;
  readonly open: readonly NeedRow[];
  readonly closed: readonly NeedRow[];
}

/** How many more closed rows each ask shows: the protocol's step for a list's size. */
export const CLOSED_STEP = 20;

const VIEW = "needs_you";
const LISTS = ["open", "closed"] as const;

/** Whether `action` isn't one a later build added, which this one has no button for. */
const isKnown = (action: unknown) =>
  typeof action !== "string" || AttentionAction.safeParse(action).success;

/**
 * A row, less the actions this build doesn't know, as a page left open over an update may be given:
 * the person still sees it, with what else it offers and the way to its agent's terminal.
 */
const KnownRow = {
  safeParse: (raw: unknown) => {
    const row: { actions?: unknown } = Object(raw);
    const { actions } = row;
    return NeedRow.safeParse(
      Array.isArray(actions) ? { ...row, actions: actions.filter(isKnown) } : raw,
    );
  },
};

const readerOf = rowReader(VIEW, KnownRow);
const countReader = fieldsReader(VIEW, NeedsYouFields);

const approverOf = (fields: NeedsYouFields): ApproverState => ({
  isOn: fields.approverOn,
  by: fields.approverBy ?? null,
  harness: fields.approverHarness ?? "claude-code",
  problem: fields.approverProblem ?? null,
  file: fields.approverFile ?? "prompts/approver.md",
});

function needsYou(body: ViewBody, read: Read<NeedRow>, fields: Read<NeedsYouFields>): NeedsYou {
  const rows = (list: string) => (body.lists[list] ?? []).flatMap((raw) => read(raw) ?? []);
  const counts = fields(body.fields);
  const open = rows("open");
  return {
    openCount: counts?.openCount ?? open.length,
    openings:
      counts?.openings ??
      open.filter((row) => row.source === "attention").map((row) => row.openedEvent),
    closedCount: counts?.closedCount ?? null,
    unansweredAt: counts?.unansweredAt ?? [],
    approver: counts === null ? null : approverOf(counts),
    notebook: counts?.filesFolder ?? null,
    open,
    closed: rows("closed"),
  };
}

/** The view, for `closed` closed rows besides the open ones. */
function useNeedsYouRef(closed: number): ViewRef {
  return useMemo(() => viewRef(VIEW, { closed }), [closed]);
}

/** What needs the person, rendering again on each change; its rows keep their identity. */
export function useNeedsYou(closed = 0): Async<NeedsYou> {
  const stores = useStores();
  const read = readerOf(stores);
  const fields = countReader(stores);
  const select = useCallback((body: ViewBody) => needsYou(body, read, fields), [read, fields]);
  return useView(useNeedsYouRef(closed), select);
}

/** How many things need the person, once known. */
export function useOpenCount(): number | undefined {
  const needs = useNeedsYou(0);
  return needs.status === "loading" ? undefined : needs.data?.openCount;
}

/** How the approver stands, once known. */
export function useApprover(): ApproverState | undefined {
  const needs = useNeedsYou(0);
  return needs.status === "loading" ? undefined : (needs.data?.approver ?? undefined);
}

/** The event `useNeedsYou` of the same `closed` was read at: no opening in it is later. */
export function useNeedsYouAt(closed = 0): number | null {
  return useViewAt(useNeedsYouRef(closed));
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

/** The words half typed to a row's agent, and what changes them. */
export function useDraft(id: string) {
  const { drafts } = useStores();
  const draft = useSyncExternalStore(drafts.watch, () => drafts.of(id));
  return { draft, drafts };
}

/**
 * What has the tab's next page take over the words half typed here, before a reload; it answers
 * false where they would be lost.
 */
export const useCarryWords = (): (() => boolean) => useStores().drafts.carry;

/**
 * Tells the drafts what is open, so the words of a dismissal since undone are kept, and an answer only
 * picked goes with its question.
 */
export function useDraftsSeeOpen(needs: NeedsYou | undefined): void {
  const { drafts } = useStores();
  useEffect(() => {
    if (needs === undefined) return;
    const ids = needs.open.map(({ id }) => id);
    drafts.seeOpen(ids, needs.openCount <= ids.length);
  }, [drafts, needs]);
}

/** The rows someone has begun to answer, each with whether its card stays though it closes. */
export function useHeldRows(): readonly HeldRow[] {
  const { drafts } = useStores();
  return useSyncExternalStore(drafts.watch, drafts.held);
}

/**
 * What the person can do to a row. Each posts once, under a key of its own unless given the key
 * of an earlier try, and rejects with a ProblemError; nothing changes here until the view does.
 * A screen that may try again takes a key from `newKey` first, and passes it to each try.
 */
export interface NeedActions {
  newKey(): string;
  answer(id: string, decision: ApprovalDecision, key?: string): Promise<void>;
  /** Denies with why: whether the agent was given it, where the daemon says. */
  deny(id: string, reason: string, key?: string): Promise<boolean | undefined>;
  /** Replies with `body`, and with `answers`, the same by question, where a harness asked them. */
  reply(id: string, body: string, key?: string, answers?: readonly QuestionAnswer[]): Promise<void>;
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
      deny: async (id, reason, key) => {
        const body = { decision: "deny", reason };
        const path = attention(id, "answer");
        const answer = await client.act(
          path,
          body,
          key ?? client.newKey(),
          AnswerAttentionResponse,
        );
        return answer.reasonGiven;
      },
      reply: (id, body, key, answers) =>
        post(
          attention(id, "reply"),
          { body, ...(answers !== undefined && { answers }) },
          key,
          ReplyAttentionResponse,
        ),
      resend: (id, key) => post(attention(id, "resend"), {}, key, ResendAttentionResponse),
      dismiss: (id, key) => post(attention(id, "dismiss"), {}, key, DismissAttentionResponse),
      dismissNotice: (id, key) =>
        post(`/v1/notices/${encodeURIComponent(id)}/dismiss`, {}, key, DismissNoticeResponse),
      reopen: (id, key) =>
        post(`/v1/needs/${encodeURIComponent(id)}/reopen`, {}, key, ReopenNeedResponse),
    };
  }, [client]);
}

/** Switches the approver on, which only a paired browser may, or off. Rejects with a ProblemError. */
export function useSwitchApprover(): (on: boolean) => Promise<void> {
  const { client } = useStores();
  return useCallback(
    async (on) => {
      await client.act("/v1/approver", { on }, client.newKey(), SwitchApproverResponse);
    },
    [client],
  );
}

/** Asks the approver about a sample request: a real call of the model, on or off. */
export function useTryApprover(): () => Promise<TryApproverResponse> {
  const { client } = useStores();
  return useCallback(
    () => client.act("/v1/approver/try", {}, client.newKey(), TryApproverResponse),
    [client],
  );
}
