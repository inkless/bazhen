import { Button } from "@bazhen/web-ui/Button.tsx";
import { TextArea } from "@bazhen/web-ui/TextArea.tsx";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { NO_ANSWER, type PageAnswer, type SentAnswer } from "../../subjects/page-answers.ts";
import { Choices } from "../needs-you/Choices.tsx";
import { SENDS } from "../send-key.ts";
import { type AnsweredBy, type Decision, answerTo, isOutdated, wasSent } from "./answering.ts";

/** The most characters a message has, which one answer may fill. */
const MOST_WORDS = 20_000;

/** The number a decision has here and in the page, filled once it is answered. */
const Badge = ({ number, isDone }: { number: number; isDone: boolean }) => (
  <span className="answers-number" data-done={isDone || undefined}>
    {number}
  </span>
);

export type LineProps = { decision: Decision; answers: AnsweredBy; onOpen: () => void };

/** A decision that isn't at hand: what it asks and what was said to it, to go to. */
export function DecisionLine({ decision, answers, onOpen }: LineProps) {
  const { number, question } = decision;
  const said = answerTo(decision, answers);
  const isSent = wasSent(decision, answers) && !answers.given.has(question);
  const words = said?.words.trim() ?? "";
  const isKnown = !isSent || answers.sent.get(question)?.to !== null;
  return (
    <button type="button" className="answers-line" onClick={onOpen}>
      <Badge number={number} isDone={said !== undefined} />
      <span className="answers-line-words">
        <span className="answers-line-question">{question}</span>
        {said === undefined ? (
          <span>Not answered</span>
        ) : !isKnown ? (
          <strong>Answered</strong>
        ) : (
          <span>
            <strong>{said.pick ?? "In your words"}</strong>
            {words !== "" && ` · ${words}`}
            {isSent && " · sent"}
          </span>
        )}
      </span>
    </button>
  );
}

export type OneDecisionProps = {
  decision: Decision;
  answers: AnsweredBy;
  isDisabled: boolean;
  /** What goes to the one before it and the next, where only one is shown. */
  steps?: ReactNode;
  /** The person went to it here and not in the page, so the focus goes with them. */
  takesFocus: boolean;
  onShow: () => void;
  onGive: (over: Partial<PageAnswer>) => void;
  /** An option was picked by a press, with nothing more to say of it. */
  onDone: () => void;
};

/** The decision at hand: what it asks, what it offers, and the person's own words once they want some. */
export function OneDecision(props: OneDecisionProps) {
  const { decision, answers, isDisabled, steps, takesFocus, onShow, onGive, onDone } = props;
  const { number, question } = decision;
  const answer = answers.given.get(question);
  const sent = answers.sent.get(question);
  const [isAgain, setAgain] = useState(false);
  const isSent = wasSent(decision, answers) && answer === undefined;
  const title = useRef<HTMLButtonElement>(null);
  const [isTaken] = useState(takesFocus);
  useEffect(() => {
    if (isTaken) title.current?.focus({ preventScroll: true });
  }, [isTaken]);
  return (
    <section data-number={number} className="answers-one" aria-label={question}>
      <div className="answers-head">
        <button
          ref={title}
          {...SENDS}
          type="button"
          className="answers-title"
          aria-description="Shows it in the page."
          onClick={onShow}
        >
          <Badge number={number} isDone={answerTo(decision, answers) !== undefined} />
          <span>{question}</span>
        </button>
        {steps}
      </div>
      {isSent && sent !== undefined && <Sent sent={sent} />}
      {isSent && !isAgain ? (
        <div>
          <Button size="sm" onPress={() => setAgain(true)}>
            Answer again
          </Button>
        </div>
      ) : (
        <Answering
          decision={decision}
          answer={answer}
          isDisabled={isDisabled}
          onGive={onGive}
          onDone={onDone}
        />
      )}
    </section>
  );
}

type AnsweringProps = Pick<OneDecisionProps, "decision" | "isDisabled" | "onGive" | "onDone"> & {
  answer: PageAnswer | undefined;
};

/** What one decision offers, and the person's own words. */
function Answering({ decision, answer, isDisabled, onGive, onDone }: AnsweringProps) {
  const { question, options, shown } = decision;
  const { pick, words } = answer ?? NO_ANSWER;
  const isOld = isOutdated(decision, answer);
  const [wantsWords, setWantsWords] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);
  // In the press itself, or a phone brings up no keyboard.
  const write = () => {
    flushSync(() => setWantsWords(true));
    field.current?.focus();
  };
  /** Whether the last thing done here was a press: the arrows pick each option they pass. */
  const isPress = useRef(false);
  const hasField = wantsWords || words !== "";
  return (
    <div
      className="answers-answering"
      onPointerDownCapture={() => {
        isPress.current = true;
      }}
      onKeyDownCapture={() => {
        isPress.current = false;
      }}
    >
      {isOld && (
        <p className="answers-why">
          {pick === null
            ? "This decision changed since you wrote your answer."
            : `This decision changed since you picked “${pick}”. Pick again.`}
        </p>
      )}
      <Choices
        ask={{ question, many: false, options }}
        name={question}
        picks={pick === null || isOld ? [] : [pick]}
        isDisabled={isDisabled}
        onPick={([picked = null]) => {
          onGive({ pick: picked, shown });
          if (picked !== null && isPress.current && !hasField) onDone();
        }}
      />
      {hasField ? (
        <TextArea
          ref={field}
          rows={2}
          label={
            <>
              Your words
              <span className="visually-hidden">: {question}</span>
            </>
          }
          value={words}
          maxLength={MOST_WORDS}
          isReadOnly={isDisabled}
          // Going on writing is no yes to what the decision became, nor to what it was before.
          onChange={(now) => onGive({ words: now, shown: isOld ? "" : shown })}
        />
      ) : (
        <div>
          <Button size="sm" variant="quiet" icon="pen-line" isDisabled={isDisabled} onPress={write}>
            {pick === null ? "Answer in your own words" : "Add a note"}
          </Button>
        </div>
      )}
      {isOld && words.trim() !== "" && (
        <div>
          <Button size="sm" isDisabled={isDisabled} onPress={() => onGive({ pick: null, shown })}>
            {pick === null ? "Keep my words" : "Keep only my words"}
          </Button>
        </div>
      )}
    </div>
  );
}

const CLOCK: Intl.DateTimeFormatOptions = { dateStyle: "medium", timeStyle: "short" };

/** What the person said, as this browser keeps it, then whom it went to and when. */
function Sent({ sent: { pick, words, to, at } }: { sent: SentAnswer }) {
  if (to === null || at === null) {
    return <p className="answers-said">Answered. This browser doesn't know what was said.</p>;
  }
  return (
    <>
      <p className="answers-told">
        {pick !== null && <strong>{pick}</strong>} {words}
      </p>
      <p className="answers-said">
        Sent to <AgentLabel label={to} />, {new Intl.DateTimeFormat(undefined, CLOCK).format(at)}
      </p>
    </>
  );
}
