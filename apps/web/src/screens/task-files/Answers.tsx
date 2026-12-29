import { Button } from "@bazhen/web-ui/Button.tsx";
import { Select } from "@bazhen/web-ui/Select.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { TextArea } from "@bazhen/web-ui/TextArea.tsx";
import type { PageDecisions } from "@bazhen/protocol/web";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { useAgentsOn, useFleet } from "../../subjects/fleet.ts";
import {
  type AnswerSend,
  NO_ANSWER,
  type PageAnswer,
  type SentAnswer,
  usePageAnswers,
} from "../../subjects/page-answers.ts";
import type { NotebookFolder } from "../../subjects/task-files.ts";
import { Choices } from "../needs-you/Choices.tsx";
import {
  type Decision,
  answersIn,
  hasEnded,
  isOutdated,
  receiversOf,
  recommendedIn,
  wasSent,
} from "./answering.ts";
import type { PanelWidth } from "./reader-widths.tsx";
import "../needs-you/needs-you.css";
import "./answers.css";

/** The most characters a message has, which one answer may fill. */
const MOST_WORDS = 20_000;

export type AnswersProps = {
  /** The page's path in the notebook, which its answers are kept by. */
  place: string;
  asks: PageDecisions;
  /** Whose the page is, which says who its answers may go to. */
  of: Pick<NotebookFolder, "task" | "project">;
  /** Where it stands beside the page, "under" it as a bar that opens it, or "away" as the person has it. */
  stands: HTMLElement | "under" | "away";
  /** How wide it is beside the page. */
  width: PanelWidth | null;
  /** The decision whose link in the page was clicked; another object each time. */
  asked: { readonly number: number } | null;
  /** Shows a decision in the page. */
  onShow: (number: number) => void;
  /** The page asks something else, or may. */
  onOther: () => void;
};

/** What a page asks the person to decide, their answers, and what sends them to an agent. */
export function Answers(props: AnswersProps) {
  const { place, asks, of, stands, width, asked, onShow, onOther } = props;
  const { decisions, mistakes, address } = asks;
  const answers = usePageAnswers(place);
  const { give, last, chosen, choose, send, isKept } = answers;
  const [isOpen, setOpen] = useState(false);
  const [openedFor, setOpenedFor] = useState(asked);
  if (asked !== openedFor) {
    setOpenedFor(asked);
    setOpen(true);
  }
  // Else it would open by itself once the room is narrow again.
  if (stands !== "under" && isOpen) setOpen(false);
  /** Those sent that the person answers again, by what stands for them. */
  const [again, setAgain] = useState<ReadonlySet<string>>(new Set());

  const fleet = useFleet();
  const on = useAgentsOn(of.task?.id ?? null);
  const agents = "data" in fleet ? (fleet.data?.agents ?? []) : [];
  const { all, usual } = receiversOf(agents, on, of.project, chosen?.id ?? null);
  // From here on it is that one or nobody: no other agent takes its place under the person's hand.
  const first = chosen === null ? usual : null;
  useEffect(() => {
    if (first !== null) choose({ id: first.id, label: first.label, isUsual: true });
  }, [first, choose]);
  const to = first ?? all.find(({ id }) => id === chosen?.id) ?? null;
  const isPlain = all.length === 1 && to !== null && chosen?.isUsual !== false;
  const { sending, open } = answersIn(decisions, answers);
  const recommended = recommendedIn(decisions, answers);
  const isSending = last.status === "sending";
  const failed = failedWords(last);
  const hasDecisions = decisions.length > 0;
  const isAnswered = hasDecisions && open.length === 0 && sending.length === 0;
  const count = isAnswered
    ? "All answered"
    : `${decisions.length - open.length} of ${decisions.length} answered`;

  const id = useId();
  const body = useRef<HTMLDivElement>(null);
  const latest = useRef<{ readonly number: number } | null>(null);
  /** The one it was drawn with was for the page before. */
  const taken = useRef(asked);
  /** Takes the person to the decision they asked for, once it is drawn. */
  const arrive = useCallback(() => {
    const number = latest.current?.number;
    const one = body.current?.querySelector<HTMLElement>(`[data-number="${number}"]`);
    if (!one) return;
    latest.current = null;
    one.scrollIntoView({ block: "start" });
    one.querySelector<HTMLElement>("input, textarea, .answers-again button")?.focus({
      preventScroll: true,
    });
  }, []);
  useEffect(() => {
    if (asked !== null && taken.current !== asked) {
      taken.current = asked;
      latest.current = asked;
    }
    // Put away, it is asked for before it is there.
    if (typeof stands !== "string") arrive();
  }, [asked, stands, arrive]);

  const show = (number: number) => {
    setOpen(false);
    onShow(number);
  };
  const sendAll = async () => {
    if (to === null) return;
    const came = await send({ address, to, sending, open });
    if (came.status === "refused" && came.isOther) onOther();
    if (came.status === "none") setAgain(new Set());
  };

  const inside = (
    <>
      <div ref={body} className="answers-body">
        {recommended.length > 0 && (
          <div>
            <Button
              size="sm"
              isDisabled={isSending}
              onPress={() => recommended.forEach(({ question, ...over }) => give(question, over))}
            >
              Accept all recommendations
            </Button>
          </div>
        )}
        {decisions.map((decision) => {
          const { number, question, shown } = decision;
          const sent = answers.sent.get(question);
          const isDone = wasSent(decision, answers) && !answers.given.has(question);
          return (
            <section
              key={question}
              data-number={number}
              className="answers-one"
              aria-labelledby={`${id}-${number}`}
            >
              <button
                type="button"
                id={`${id}-${number}`}
                className="answers-title"
                aria-describedby={`${id}-shows`}
                onClick={() => show(number)}
              >
                {`${number}. ${question}`}
              </button>
              {isDone && sent !== undefined && <Sent sent={sent} />}
              {isDone && !again.has(shown) ? (
                <div className="answers-again">
                  <Button size="sm" onPress={() => setAgain(new Set([...again, shown]))}>
                    Answer again
                  </Button>
                </div>
              ) : (
                <One
                  decision={decision}
                  answer={answers.given.get(question)}
                  isDisabled={isSending}
                  onGive={(over) => give(question, over)}
                />
              )}
            </section>
          );
        })}
        <span id={`${id}-shows`} hidden>
          Shows it in the page.
        </span>
        {mistakes.map(({ number, question, says }) => (
          <p key={`${number} ${says}`} className="answers-said">
            {number === null
              ? `Something is wrong with what the page asks: ${says}.`
              : `${number}. ${question ?? "A decision"} can't be answered here: ${says}.`}
          </p>
        ))}
      </div>
      {hasDecisions && (
        <div className="answers-foot">
          {all.length > 0 && !isPlain && (
            <Select
              label="Send to"
              showLabel
              choices={all.map((one) => ({
                id: one.id,
                label: one.label,
                note: hasEnded(one) ? "not running" : null,
              }))}
              selected={to?.id ?? null}
              onSelect={(one) => choose({ id: one.id, label: one.label, isUsual: false })}
              placeholder="Choose an agent"
            />
          )}
          {failed !== null && (
            <p role="alert" className="answers-why">
              {failed}
            </p>
          )}
          {to !== null && hasEnded(to) && (
            <p className="answers-why">
              <AgentLabel label={to.label} /> isn't running. It gets them once it is started again.
            </p>
          )}
          {chosen !== null && to === null && fleet.status === "ready" && (
            <p className="answers-why">
              <AgentLabel label={chosen.label} /> takes no messages any more.
            </p>
          )}
          {all.length === 0 && fleet.status === "ready" && (
            <p className="answers-why">No agent is open to send them to. Your answers stay here.</p>
          )}
          {!isKept && (
            <p className="answers-why">
              This browser couldn't save your answers. They are lost when you close or reload this
              page.
            </p>
          )}
          <span className="answers-count" role="status">
            {count}
          </span>
          <SendButton
            to={to?.label ?? null}
            isAtOnce={stands !== "under"}
            isDisabled={to === null || sending.length === 0}
            isPending={isSending}
            onSend={() => void sendAll()}
          />
        </div>
      )}
    </>
  );
  if (stands === "away") return null;
  if (stands !== "under") {
    return createPortal(
      <aside
        className="answers"
        aria-label="Your answers"
        style={width === null ? undefined : { inlineSize: width.width }}
      >
        {width?.edge}
        <h2>Your answers</h2>
        {inside}
      </aside>,
      stands,
    );
  }
  return (
    <>
      <div className="answers-bar">
        <span className="answers-count">
          {hasDecisions ? count : "What this page asks can't be answered here"}
        </span>
        <Button variant={hasDecisions ? "primary" : "secondary"} onPress={() => setOpen(true)}>
          {hasDecisions ? (isAnswered ? "Your answers" : "Answer") : "See why"}
        </Button>
      </div>
      <Sheet title="Your answers" side="bottom" isOpen={isOpen} onOpenChange={setOpen}>
        <div className="answers-sheet">
          {inside}
          <WhenDrawn onDrawn={arrive} />
        </div>
      </Sheet>
    </>
  );
}

/** How long after the sheet is drawn it takes a press on what sends, in milliseconds. */
const CALM = 1000;

/**
 * Sends the answers. In the sheet it stands where the bar's button was, so a second tap on that one
 * would send a draft unread: there it waits until the sheet has been still for a moment.
 */
function SendButton({
  to,
  isAtOnce,
  isDisabled,
  isPending,
  onSend,
}: {
  /** The label of the agent they go to, or null for none yet. */
  to: string | null;
  isAtOnce: boolean;
  isDisabled: boolean;
  isPending: boolean;
  onSend: () => void;
}) {
  const [isCalm, setCalm] = useState(isAtOnce);
  useEffect(() => {
    const timer = setTimeout(() => setCalm(true), CALM);
    return () => clearTimeout(timer);
  }, []);
  return (
    <Button
      variant="primary"
      isDisabled={isDisabled || !isCalm}
      isPending={isPending}
      onPress={onSend}
    >
      {to === null ? (
        "Send"
      ) : (
        <span>
          Send to <AgentLabel label={to} />
        </span>
      )}
    </Button>
  );
}

/** What to say of the last send, or null where it arrived or there was none. */
function failedWords(last: AnswerSend): string | null {
  if (last.status === "refused") return `Not sent: ${last.why}.`;
  if (last.status !== "unsure") return null;
  return `They may not have arrived: ${last.why}.`;
}

/** What one decision offers, and the person's own words. */
function One({
  decision,
  answer,
  isDisabled,
  onGive,
}: {
  decision: Decision;
  answer: PageAnswer | undefined;
  isDisabled: boolean;
  onGive: (over: Partial<PageAnswer>) => void;
}) {
  const { question, options, shown } = decision;
  const { pick, words } = answer ?? NO_ANSWER;
  const isOld = isOutdated(decision, answer);
  return (
    <>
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
        onPick={(picks) => onGive({ pick: picks[0] ?? null, shown })}
      />
      <TextArea
        rows={1}
        label={
          <>
            Add to it, or answer in your own words
            <span className="visually-hidden">: {question}</span>
          </>
        }
        value={words}
        maxLength={MOST_WORDS}
        isReadOnly={isDisabled}
        // Going on writing is no yes to what the decision became, nor to what it was before.
        onChange={(now) => onGive({ words: now, shown: isOld ? "" : shown })}
      />
      {isOld && words.trim() !== "" && (
        <div>
          <Button size="sm" isDisabled={isDisabled} onPress={() => onGive({ pick: null, shown })}>
            {pick === null ? "Keep my words" : "Keep only my words"}
          </Button>
        </div>
      )}
    </>
  );
}

const CLOCK: Intl.DateTimeFormatOptions = { dateStyle: "medium", timeStyle: "short" };

/** What the person said, as this browser keeps it, then whom it went to and when. */
const Sent = ({ sent: { pick, words, to, at } }: { sent: SentAnswer }) => (
  <>
    <p className="answers-told">
      {pick !== null && <strong>{pick}</strong>} {words}
    </p>
    <p className="answers-said">
      Sent to <AgentLabel label={to} />, {new Intl.DateTimeFormat(undefined, CLOCK).format(at)}
    </p>
  </>
);

/** Calls `onDrawn` once what it stands in is drawn and still. */
function WhenDrawn({ onDrawn }: { onDrawn: () => void }) {
  const latest = useRef(onDrawn);
  useEffect(() => {
    latest.current = onDrawn;
  });
  useEffect(() => {
    const timer = setTimeout(() => latest.current(), 0);
    return () => clearTimeout(timer);
  }, []);
  return null;
}
