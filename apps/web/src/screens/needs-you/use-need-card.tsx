import {
  AnswerAttentionRequest,
  type AskedQuestion,
  SendMessageRequest,
} from "@bazhen/protocol/web";
import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { navigate } from "../../shell/router.tsx";
import type { AskedPageRow } from "../../subjects/asked-pages.ts";
import {
  type Answered,
  type NeedRow,
  UNANSWERED,
  useDraft,
  useNeedActions,
} from "../../subjects/needs-you.ts";
import { usePageLayout } from "../../subjects/page-layout.ts";
import { saidNo } from "../../subjects/refusal.ts";
import { placeOf } from "../../subjects/task-files.ts";
import { DENIED, type Unsent } from "./CardOver.tsx";
import { isAnswer, partsOf, questionFor, replyOf } from "./asked-text.ts";
import { ACTIONS, type Action } from "./card-actions.ts";
import { isBox } from "./card-keys.ts";
import { kindOf, whose } from "./card-kinds.tsx";
import { useAttempt } from "./use-attempt.ts";
import { useBoxFocus } from "./use-box-focus.ts";

/** A reply goes as a message, so it is held to a message's length. */
const REPLY_MAX = SendMessageRequest.shape.body.maxLength ?? undefined;

const REASON_MAX = AnswerAttentionRequest.shape.reason.unwrap().maxLength ?? undefined;

/**
 * How long the words for the question `at` may be, given the other `answers`: all that may be picked
 * and written goes in the same message.
 */
function wordsMax(
  asks: readonly AskedQuestion[],
  answers: readonly Answered[],
  at: number,
): number | undefined {
  if (asks.length === 0 || REPLY_MAX === undefined) return REPLY_MAX;
  const most = answers.map(({ text }, one) => ({
    picks: asks[one]?.options.map(({ label }) => label) ?? [],
    text: one === at || text.trim() === "" ? "x" : text,
  }));
  return Math.max(REPLY_MAX - replyOf(asks, most).length, 0);
}

/** An item that says nothing of what it asks: one array, so that nothing is drawn again for it. */
const NO_ASKS: readonly AskedQuestion[] = [];

/**
 * What a card of the row `row` knows and can do, apart from how it is drawn: what is picked and
 * written in it, what it offers now, and the doing of each. `ended` and `page` are as the card has
 * them. `element` and `sender` go on its element and on its Send.
 */
export function useNeedCard(row: NeedRow, ended: boolean, page: AskedPageRow | undefined) {
  const actions = useNeedActions();
  const { act, pending: waiting, flying, label } = useAttempt(row, actions);
  // A row that has ended changes no more, so what was done waits for nothing past its answer.
  const pending = ended ? flying : waiting;
  const { draft, drafts } = useDraft(row.id);
  const { text, picks } = draft ?? UNANSWERED;
  const { asks: questions = NO_ASKS } = row;
  const several = questions.length > 1;
  const answers = [
    { text, picks },
    ...questions.slice(1).map((_, at) => draft?.more[at] ?? UNANSWERED),
  ];
  const answer = replyOf(questions, answers);
  const isWritten = answers.some((one) => one.text !== "");
  const isPicked = answers.some((one) => one.picks.length > 0);
  const unsent: Unsent = isPicked ? "answer" : isWritten ? "words" : "nothing";
  // Focus in the box keeps it, whatever came of the item: with the box gone, focus would pass on
  // and the letters with it.
  const inHand = draft !== undefined && (draft.typing || !draft.putAway);
  const [replying, setReplying] = useState(inHand);
  const element = useRef<HTMLLIElement>(null);
  const sender = useRef<HTMLButtonElement>(null);
  const kind = kindOf(row);
  const offers = (action: Action) => !ended && row.actions.includes(action);
  const asks = kind.isAsked === true && page === undefined;
  // The box of an approval takes why it is denied: nothing else is said to an agent waiting on one.
  const denies = kind.takesReason === true && !row.actions.includes("reply");
  const takesWords = offers(denies ? "deny" : "reply");
  const boxed = takesWords ? asks || replying : inHand;
  const outcome = draft?.outcome ?? "none";
  const sent = outcome === "sent" || DENIED[outcome] !== undefined;
  const over = boxed && !takesWords && (sent || !pending);
  const reply = denies ? "Your reason" : kind.isAsked ? "Your answer" : "Your message";
  const verb = denies ? ACTIONS.deny.name : reply;
  const sending = pending && label === verb;
  const isFixed = sending || (sent && unsent === "nothing");

  useEffect(() => {
    if (!ended) drafts.follow(row);
  }, [drafts, ended, row]);
  useEffect(() => {
    if (boxed && !ended) drafts.takeUp(row.id);
  }, [boxed, drafts, ended, row.id]);
  // A box that goes takes its focus with it, and not every browser says so.
  useEffect(() => (boxed ? () => drafts.leave(row.id) : undefined), [boxed, drafts, row.id]);
  const focus = useBoxFocus(element, row, { isOver: over, isEnded: ended });

  const { agentId } = row;
  const { showAnswers } = usePageLayout();
  const openPage = (asked: AskedPageRow) => {
    showAnswers(true);
    navigate({ name: "notebook-file", path: placeOf(asked) });
  };
  const open = agentId === null ? undefined : () => navigate({ name: "agent", id: agentId });

  /** Focuses the first control of the question `at` that `first` names, or the first of any. */
  const focusOn = (at: number, first?: string) => {
    const within = several
      ? element.current?.querySelector(`[data-question="${at}"]`)
      : element.current;
    const any = ".need-choices input, textarea";
    const control =
      (first !== undefined && within?.querySelector(first)) || within?.querySelector(any);
    if (control instanceof HTMLElement) control.focus();
  };
  const write = (at: number) => {
    // Drawn at once, so the press that asked for the box can focus it: a phone's keyboard opens
    // only then.
    flushSync(() => setReplying(true));
    focusOn(at, "textarea");
  };
  const press = (action: Action) => {
    const { name, run } = ACTIONS[action];
    if (run === undefined) {
      write(questionFor(answers, null));
      return;
    }
    const isDismissed = action === "dismiss";
    // A press that moves no focus, as a screen reader's, would leave it in the box.
    if (isDismissed && isBox(document.activeElement)) element.current?.focus();
    act(name, async (key) => {
      await run(row, actions, key);
      if (isDismissed) drafts.dismiss(row.id);
    });
  };
  const sendWords = async (key: string) => {
    if (denies) {
      drafts.denied(row, text, await actions.deny(row.id, text, key));
      return;
    }
    const parts = kind.takesParts && questions.length > 0 ? partsOf(answers) : undefined;
    await actions.reply(row.id, answer, key, parts);
    drafts.land(row, text, picks, draft?.more);
  };
  const send = () =>
    act(
      verb,
      async (key) => {
        try {
          await sendWords(key);
        } catch (error) {
          if (!saidNo(error)) drafts.doubt(row.id);
          throw error;
        }
      },
      <>
        It isn't known whether {denies ? "your denial" : reply.toLowerCase()} reached {whose(row)}.
      </>,
    );
  const canSend = boxed && !over && !pending && answers.every(isAnswer);
  const cancel = () => {
    setReplying(false);
    drafts.putAway(row.id);
    element.current?.focus();
  };

  return {
    element,
    sender,
    focus,
    kind,
    questions,
    several,
    answers,
    answer,
    unsent,
    outcome,
    offers,
    asks,
    denies,
    takesWords,
    boxed,
    over,
    reply,
    pending,
    sending,
    isFixed,
    canSend,
    /** Whether what the button `name` does is under way. */
    isDoing: (name: string) => pending && label === name,
    maxLength: (at: number) => (denies ? REASON_MAX : wordsMax(questions, answers, at)),
    press,
    write,
    send,
    cancel,
    pick: (next: readonly string[], at: number) => drafts.pick(row, next, at),
    type: (words: string, at: number) => drafts.write(row, words, at),
    discard: () => drafts.discard(row.id),
    open,
    openPage,
    focusOn,
  };
}
