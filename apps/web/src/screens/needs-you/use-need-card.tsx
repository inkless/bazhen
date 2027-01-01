import {
  AnswerAttentionRequest,
  type AskedQuestion,
  SendMessageRequest,
} from "@bazhen/protocol/web";
import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { Stop } from "../../shell/keys/part.ts";
import { isBelow, isInSight, putOn, readOn, stopIn, stopsIn } from "../../shell/keys/stops.ts";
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
import { ACTIONS, type Action, DRAWN } from "./card-actions.ts";
import { kindOf, whose } from "./card-kinds.tsx";
import { CARD, PAGE, answerStop, boxStop, isBox } from "./card-stops.ts";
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
 * them. `element` goes on its element.
 */
export function useNeedCard(row: NeedRow, ended: boolean, page: AskedPageRow | undefined) {
  const actions = useNeedActions();
  const { act: attempt, pending: waiting, flying, label } = useAttempt(row, actions);
  // A row that has ended changes no more, so what was done waits for nothing past its answer.
  const pending = ended ? flying : waiting;
  const { draft, drafts } = useDraft(row.id);
  const act: typeof attempt = (name, run, doubt) =>
    attempt(
      name,
      async (key) => {
        const end = drafts.startPress(row.id);
        try {
          await run(key);
        } finally {
          end();
        }
      },
      doubt,
    );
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
  const openPage =
    page &&
    (() => {
      showAnswers(true);
      navigate({ name: "notebook-file", path: placeOf(page) });
    });
  const open = agentId === null ? undefined : () => navigate({ name: "agent", id: agentId });

  /** Goes to a stop, or to the card itself for one it doesn't have now, and gives where it went. */
  const goTo = (stop: Stop) => {
    const card = element.current;
    const to = card === null ? null : (stopIn(card, stop ?? CARD) ?? card);
    if (to !== null) putOn(to);
    return to;
  };
  const shows = (stop: Stop) => {
    const to = element.current && stopIn(element.current, stop ?? CARD);
    return to ? isInSight(to) : false;
  };
  const write = (at: number) => {
    // Drawn at once, so the press that asked for the box can focus it: a phone's keyboard opens
    // only then.
    flushSync(() => setReplying(true));
    goTo(boxStop(at));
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
    flushSync(() => {
      setReplying(false);
      drafts.putAway(row.id);
    });
    goTo("write");
  };

  /** Where the cursor begins: on what is left to send, else the first answer or button; words are read first. */
  const begins = () => {
    if (canSend) return "send";
    const at = questionFor(answers, null);
    if (boxed) return (questions[at]?.options.length ?? 0) > 0 ? answerStop(at, 0) : CARD;
    if (page !== undefined) return PAGE;
    const first = DRAWN.find(offers);
    return first === "reply" ? "write" : (first ?? "terminal");
  };
  const begin = begins();

  return {
    element,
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
    /** Puts away a box that was asked for; none for one that stands there from the start. */
    cancel: boxed && !over && !asks ? cancel : undefined,
    pick: (next: readonly string[], at: number) => drafts.pick(row, next, at),
    type: (words: string, at: number) => drafts.write(row, words, at),
    discard: () => drafts.discard(row.id),
    open,
    openPage,
    begin,
    reasoning: denies && boxed,
    /** What was written of a reason, and put away: the plain answers don't send it. */
    isKept: denies && !boxed && text.trim() !== "",
    goTo,
    shows,
    /** Whether its last stop is below what is in sight, so that not all can have been read. */
    isUnread: () => {
      const last = element.current && stopsIn(element.current).at(-1);
      return last ? isBelow(last) : false;
    },
    readOn: (by: 1 | -1) => {
      if (element.current !== null) readOn(element.current, by);
    },
  };
}

export type NeedCard = ReturnType<typeof useNeedCard>;
