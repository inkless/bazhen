import type { PageDecision, PageDecisions, PageQuestion } from "@bazhen/protocol/web";
import {
  NO_ANSWER,
  type PageAnswer,
  type PageAnswers,
  type Sending,
  type SentAnswer,
} from "../../subjects/page-answers.ts";
import type { Picked } from "./marks.ts";

export type Decision = PageDecision;

export type AnsweredBy = Pick<PageAnswers, "given" | "sent">;

/** What a page asks, and which questions of agents about it are open. */
export type Asked = Pick<PageDecisions, "decisions" | "mistakes" | "asked">;

/**
 * `answers` with what is known of those sent from elsewhere, by `asks` as it was read at `readAt`.
 * While agents' questions about the page are open, a decision is answered once it counts for each of
 * them, so one that asks anew has it open again; what was sent since `readAt` can't be in them yet.
 */
export function knownBy(
  answers: PageAnswers,
  { decisions, asked = [] }: Asked,
  readAt: number,
): AnsweredBy {
  if (asked.length === 0) return answers;
  const sent = new Map<string, SentAnswer>();
  for (const { question, shown } of decisions) {
    const here = answers.sent.get(question);
    const isCounted = asked.every(({ answered }) => answered.includes(shown));
    if (here?.shown === shown && (isCounted || (here.at ?? 0) >= readAt)) sent.set(question, here);
    else if (isCounted) sent.set(question, { ...NO_ANSWER, shown, to: null, at: null });
  }
  return { given: answers.given, sent };
}

/**
 * The decisions `known` to be answered from elsewhere that this browser doesn't have so in `kept`. Once
 * the questions about the page are closed, nothing else tells of them.
 */
export const answeredElsewhere = (
  decisions: readonly Decision[],
  known: AnsweredBy,
  kept: AnsweredBy,
): readonly Decision[] =>
  decisions.filter(
    (one) =>
      known.sent.get(one.question)?.to === null && wasSent(one, known) && !wasSent(one, kept),
  );

/** The questions of agents that are closed once `sending` is sent: all the page asks is answered then. */
export const closedBy = (
  { decisions, mistakes, asked = [] }: Asked,
  sending: readonly Sending[],
): readonly PageQuestion[] =>
  mistakes.length > 0 || decisions.length === 0
    ? []
    : asked.filter(({ answered }) =>
        decisions.every(
          ({ shown }) => answered.includes(shown) || sending.some((one) => one.shown === shown),
        ),
      );

/** Whether `answer` was given to what `decision` asked before, and may mean another thing now. */
export const isOutdated = ({ shown }: Decision, answer: PageAnswer | undefined): boolean =>
  answer !== undefined && answer.shown !== shown;

/** Whether what `decision` asks now was answered already. */
export const wasSent = ({ question, shown }: Decision, { sent }: AnsweredBy): boolean =>
  sent.get(question)?.shown === shown;

/** What `decision` is answered by as it asks now, sent or not; undefined where it is open. */
export function answerTo(
  decision: Decision,
  { given, sent }: AnsweredBy,
): PageAnswer | SentAnswer | undefined {
  const { question, shown } = decision;
  const answer = given.get(question);
  const isSaid = answer !== undefined && (answer.pick !== null || answer.words.trim() !== "");
  if (isSaid && !isOutdated(decision, answer)) return answer;
  const before = sent.get(question);
  return before?.shown === shown ? before : undefined;
}

/** What each of `decisions` is answered by, for the page to show: the option by where it stands. */
export function picksIn(
  decisions: readonly Decision[],
  answers: AnsweredBy,
): ReadonlyMap<number, Picked> {
  const picks = new Map<number, Picked>();
  for (const decision of decisions) {
    const answer = answerTo(decision, answers);
    if (answer === undefined) continue;
    const at = decision.options.findIndex(({ label }) => label === answer.pick);
    picks.set(decision.number, at === -1 ? "words" : at + 1);
  }
  return picks;
}

/** What of `decisions` can be sent as it is answered, and the `shown` of each that stays open. */
export function answersIn(
  decisions: readonly Decision[],
  answers: AnsweredBy,
): { readonly sending: readonly Sending[]; readonly open: readonly string[] } {
  const sending: Sending[] = [];
  const open: string[] = [];
  for (const decision of decisions) {
    const { question, shown } = decision;
    const answer = answers.given.get(question);
    const isSaid = answer !== undefined && (answer.pick !== null || answer.words.trim() !== "");
    if (isSaid && !isOutdated(decision, answer)) sending.push({ question, ...answer });
    else if (!wasSent(decision, answers)) open.push(shown);
  }
  return { sending, open };
}

/** What the page recommends for each of `decisions` with no answer yet, as an answer to it. */
export const recommendedIn = (
  decisions: readonly Decision[],
  answers: AnsweredBy,
): readonly Omit<Sending, "words">[] =>
  decisions.flatMap((decision) => {
    const best = decision.options.find(({ recommended }) => recommended);
    const isAnswered = answers.given.has(decision.question) || wasSent(decision, answers);
    if (best === undefined || isAnswered) return [];
    return [{ question: decision.question, shown: decision.shown, pick: best.label }];
  });

/** An agent that answers may go to. */
export type Receiver = { readonly id: string; readonly project: string; readonly state: string };

/** Those that take no message any more. */
const GONE: ReadonlySet<string> = new Set(["closing", "closed", "failed"]);

/** Those that read one only once they are started again. */
const ENDED: ReadonlySet<string> = new Set(["exited", "lost"]);

export const hasEnded = ({ state }: Receiver): boolean => ENDED.has(state);

/**
 * Whom of `agents` the answers to a page in `folder` may go to: those `on` its task, or with none
 * those of its project, or any where it is in none; and `chosen` and the `askers` with an open question
 * about it, wherever they are by now. The `usual` is one that runs: the only asker, unless the page
 * `isOfTask` and it isn't on that, or else the one known to be the only one on the task. Any other is
 * for the person to choose.
 */
export function receiversOf<R extends Receiver>(
  agents: readonly R[],
  { ids, areAll }: { readonly ids: ReadonlySet<string>; readonly areAll: boolean },
  project: string | null,
  chosen: string | null,
  askers: readonly string[] = [],
  isOfTask = true,
): { readonly all: readonly R[]; readonly usual: R | null } {
  const open = agents.filter(({ state }) => !GONE.has(state));
  const onIt = open.filter(({ id }) => ids.has(id));
  const [asker] = askers.length === 1 ? askers : [];
  const isItsAsker = ({ id }: R) => id === asker && (!isOfTask || ids.has(id));
  const isAlone = ({ id }: R) => areAll && ids.size === 1 && ids.has(id);
  const running = open.filter((one) => !hasEnded(one));
  const usual = running.find(isItsAsker) ?? running.find(isAlone) ?? null;
  const isOne = (one: R) =>
    onIt.length > 0 ? ids.has(one.id) : project === null || one.project === project;
  const isWanted = (one: R) => one.id === chosen || askers.includes(one.id) || isOne(one);
  return { all: open.filter(isWanted), usual };
}
