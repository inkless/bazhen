import type { PageDecision } from "@bazhen/protocol/web";
import type { PageAnswer, PageAnswers, Sending, SentAnswer } from "../../subjects/page-answers.ts";
import type { Picked } from "./marks.ts";

export type Decision = PageDecision;
export type AnsweredBy = PageAnswers;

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
 * those of its project, or any where it is in none; and `chosen`, wherever it is by now. The `usual`
 * is one that runs and is known to be the only one on the task: any other is for the person to choose.
 */
export function receiversOf<R extends Receiver>(
  agents: readonly R[],
  { ids, areAll }: { readonly ids: ReadonlySet<string>; readonly areAll: boolean },
  project: string | null,
  chosen: string | null,
): { readonly all: readonly R[]; readonly usual: R | null } {
  const open = agents.filter(({ state }) => !GONE.has(state));
  const onIt = open.filter(({ id }) => ids.has(id));
  const isAlone = areAll && ids.size === 1;
  const usual = isAlone ? (onIt.find((one) => !hasEnded(one)) ?? null) : null;
  const isOne = (one: R) =>
    onIt.length > 0 ? ids.has(one.id) : project === null || one.project === project;
  return { all: open.filter((one) => one.id === chosen || isOne(one)), usual };
}
