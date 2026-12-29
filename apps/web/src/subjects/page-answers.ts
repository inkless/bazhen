import { AnswerPageResponse, ClosePageResponse } from "@bazhen/protocol/web";
import { useCallback, useEffect, useMemo, useSyncExternalStore } from "react";
import { useStores } from "../store/hooks.ts";
import {
  NO_ANSWER,
  type PageAnswer,
  type PageAnswers,
  type Sending,
  type SentAnswer,
} from "../store/page-answers.ts";
import type { AnswerSend, SendTo } from "../store/page-sends.ts";
import { refusalOf } from "./refusal.ts";

export { NO_ANSWER };
export type { AnswerSend, PageAnswer, PageAnswers, SendTo, Sending, SentAnswer };

/** The answers of one send. */
export type Answering = {
  /** The page's address in its folder's list. */
  readonly address: string;
  readonly to: { readonly id: string; readonly label: string };
  readonly sending: readonly Sending[];
  /** The `shown` of each decision that stays open. */
  readonly open: readonly string[];
};

/**
 * Closes each question in Needs you about the page at `address`, of which nothing is left to answer.
 * It answers why it couldn't, or null once it did.
 */
export function useCloseQuestions(): (address: string) => Promise<string | null> {
  const { client } = useStores();
  return useCallback(
    async (address) => {
      try {
        const path = "/v1/notebook-answers/close";
        await client.act(path, { address }, client.newKey(), ClosePageResponse);
        return null;
      } catch (error) {
        return refusalOf(error).message ?? (error instanceof Error ? error.message : String(error));
      }
    },
    [client],
  );
}

/** The person's answers to the page at `page` of the notebook, unsent and sent. */
export function useAnswersTo(page: string): PageAnswers {
  const { pageAnswers } = useStores();
  return useSyncExternalStore(pageAnswers.watch, () => pageAnswers.of(page));
}

/** The person's answers to the page at `page` of the notebook, unsent and sent, and what sends them. */
export function usePageAnswers(page: string): PageAnswers & {
  readonly isKept: boolean;
  readonly give: (question: string, over: Partial<PageAnswer>) => void;
  readonly last: AnswerSend;
  /** Whom they go to, null until one is chosen: the same after the page was left with some unsent. */
  readonly chosen: SendTo | null;
  readonly choose: (to: SendTo) => void;
  /** Sends them, all or none. The same again after a failure arrives once. */
  readonly send: (answering: Answering) => Promise<AnswerSend>;
} {
  const { client, pageAnswers, pageSends } = useStores();
  const kept = useAnswersTo(page);
  const isKept = useSyncExternalStore(pageAnswers.watch, () => pageAnswers.isKept(page));
  const last = useSyncExternalStore(pageSends.watch, () => pageSends.of(page));
  const chosen = useSyncExternalStore(pageSends.watch, () => pageSends.to(page));
  const choose = useCallback((to: SendTo) => pageSends.choose(page, to), [pageSends, page]);
  useEffect(
    () => () => {
      const isOver = pageAnswers.of(page).given.size === 0 && pageSends.of(page).status === "none";
      if (isOver) pageSends.choose(page, null);
    },
    [pageAnswers, pageSends, page],
  );
  const give = useCallback(
    (question: string, over: Partial<PageAnswer>) => pageAnswers.give(page, question, over),
    [pageAnswers, page],
  );
  const send = useCallback(
    async ({ address, to, sending, open }: Answering): Promise<AnswerSend> => {
      const answers = sending.map(({ shown, pick, words }) => ({
        shown,
        ...(pick !== null && { pick }),
        ...(words.trim() !== "" && { words }),
      }));
      const asked = { address, agentId: to.id, answers, open };
      const key = pageSends.begin(page, JSON.stringify(asked));
      if (key === null) return pageSends.of(page);
      try {
        await client.act("/v1/notebook-answers", asked, key, AnswerPageResponse);
        pageAnswers.land(page, sending, to.label, Date.now());
        pageSends.end(page, { status: "none" });
      } catch (error) {
        const { code, message } = refusalOf(error);
        const why = message ?? (error instanceof Error ? error.message : String(error));
        const isNo = typeof code === "string";
        const isOther = code === "conflict";
        pageSends.end(page, isNo ? { status: "refused", why, isOther } : { status: "unsure", why });
      }
      return pageSends.of(page);
    },
    [client, pageAnswers, pageSends, page],
  );
  return useMemo(
    () => ({ ...kept, isKept, give, last, chosen, choose, send }),
    [kept, isKept, give, last, chosen, choose, send],
  );
}
