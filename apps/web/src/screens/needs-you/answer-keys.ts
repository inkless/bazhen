import type { AskedQuestion } from "@bazhen/protocol/web";
import { flushSync } from "react-dom";
import type { PartKeys, Stop } from "../../shell/keys/part.ts";
import type { Answered } from "../../subjects/needs-you.ts";
import { nextOpen, pickedAfter, questionFor } from "./asked-text.ts";
import { answerStop, askedAt, boxStop } from "./card-stops.ts";

/** Questions with what is answered so far, as the keys that answer them find them. */
export interface Answering {
  readonly questions: readonly AskedQuestion[];
  readonly answers: readonly Answered[];
  /** An answer can be picked and written now. */
  readonly canAnswer: boolean;
  readonly pick: (picks: readonly string[], at: number) => void;
  /** Shows the box for the words on the question `at` and goes into it. */
  readonly write: (at: number) => void;
  /** Puts away a box that was asked for; none for one that stands there from the start. */
  readonly cancel?: (() => void) | undefined;
  /** Goes to a stop, or to the part itself for one it doesn't have, and gives where it went. */
  readonly goTo: (stop: Stop) => HTMLElement | null;
  /** Whether that stop is there and in sight now. */
  readonly shows: (stop: Stop) => boolean;
}

/** Where the next question after `at` with no answer in `answers` begins, or Send where none is left. */
export function nextStop({ questions }: Answering, answers: readonly Answered[], at: number): Stop {
  const next = nextOpen(answers, at);
  if (next === null) return "send";
  return (questions[next]?.options.length ?? 0) > 0 ? answerStop(next, 0) : boxStop(next);
}

/** What the keys that answer `asked` do now, with focus on `stop`. */
export function answerKeys(
  asked: Answering,
  stop: Stop,
): PartKeys<"cursor.take" | "answer.pick" | "answer.write" | "answer.leave"> {
  const { questions, answers, canAnswer, goTo } = asked;
  const on = askedAt(stop);
  const at = questionFor(answers, on?.at ?? null);
  const ask = questions[at];
  const labels = ask?.options.map(({ label }) => label) ?? [];
  const { picks = [], text = "" } = answers[at] ?? {};

  /** Picks `label`, or takes its tick back, drawn at once so that Send can be gone to. */
  const pick = (label: string) => {
    const now = ask?.many === true ? pickedAfter(ask, picks, label) : [label];
    flushSync(() => asked.pick(now, at));
    return answers.map((one, other) => (other === at ? { ...one, picks: now } : one));
  };
  const numbered = (place: number) => {
    const label = labels[place];
    if (label !== undefined) pick(label);
    if (label !== undefined) goTo(answerStop(at, place));
    else if (place === labels.length && ask?.picksOnly !== true) goTo(boxStop(at));
  };
  /** Ticks an answer; one of a question that takes one, or ticked already, goes on or is sent. */
  const take = (label: string) => {
    const isPicked = picks.includes(label);
    const now = isPicked ? answers : pick(label);
    if (ask?.many === true && !isPicked) return;
    const next = nextStop(asked, now, at);
    const isShown = asked.shows(next);
    const to = goTo(next);
    if (questions.length === 1 && isShown) to?.click();
  };
  const leave = () => {
    if (text.trim() !== "") goTo(nextStop(asked, answers, at));
    else if (asked.cancel !== undefined) asked.cancel();
    else goTo(answerStop(at, 0));
  };
  const label = on?.place === undefined ? undefined : labels[on.place];
  return {
    "cursor.take": canAnswer && label !== undefined ? () => take(label) : undefined,
    "answer.pick": canAnswer && labels.length > 0 ? numbered : undefined,
    "answer.write": canAnswer && ask?.picksOnly !== true ? () => asked.write(at) : undefined,
    "answer.leave": on !== null && on.place === undefined ? leave : undefined,
  };
}
