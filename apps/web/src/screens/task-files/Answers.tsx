import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { Select } from "@bazhen/web-ui/Select.tsx";
import type { PageDecisions } from "@bazhen/protocol/web";
import {
  type KeyboardEvent,
  type RefObject,
  use,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { PanelCorner } from "../../shell/PanelCorner.tsx";
import { AgentLabel } from "../../subjects/agent-name.tsx";
import { useAgentsOn, useFleet } from "../../subjects/fleet.ts";
import { type AnswerSend, usePageAnswers } from "../../subjects/page-answers.ts";
import type { NotebookFolder } from "../../subjects/task-files.ts";
import { SENDS, sendOn } from "../send-key.ts";
import { AnswerSheet, HeightContext } from "./AnswerSheet.tsx";
import {
  type Decision,
  answeredElsewhere,
  answersIn,
  closedBy,
  hasEnded,
  knownBy,
  receiversOf,
  recommendedIn,
} from "./answering.ts";
import { Fates } from "./Fates.tsx";
import { DecisionLine, OneDecision } from "./OneDecision.tsx";
import type { PanelWidth } from "./reader-widths.tsx";
import type { Hand } from "./showing.ts";
import "../needs-you/needs-you.css";
import "./answers.css";

export type AnswersProps = {
  /** The page's path in the notebook, which its answers are kept by. */
  place: string;
  asks: PageDecisions;
  /** When that was read. */
  readAt: number;
  /** Whose the page is, which says who its answers may go to. */
  of: Pick<NotebookFolder, "task" | "project">;
  /** Where it stands beside the page, "over" its foot as a sheet, or "away" as the person has it. */
  stands: HTMLElement | "over" | "away";
  /** How wide it is beside the page. */
  width: PanelWidth | null;
  /** The page and what is around it, which the sheet stands over, and what of its foot that covers. */
  room: RefObject<HTMLElement | null>;
  onCover: (px: number) => void;
  /** The decision at hand, in the page too. */
  hand: Hand | null;
  onHand: (hand: Hand) => void;
  /** Puts it away. */
  onHide: () => void;
  /** The page asks something else, or may, or who asks of it changed. */
  onOther: () => void;
};

/** How long a pick is seen before the next decision is at hand, in milliseconds. */
const SEEN_MS = 450;

/**
 * What a page asks the person to decide, their answers, and what sends them to an agent. One decision
 * is at hand, the same as in the page, and the others are a line each.
 */
export function Answers(props: AnswersProps) {
  const { place, asks, readAt, of, stands, width, room, onCover } = props;
  const { hand, onHand, onHide, onOther } = props;
  const { decisions, mistakes, address, asked = [] } = asks;
  const kept = usePageAnswers(place);
  const { give, note, last, chosen, choose, send, isKept } = kept;
  const answers = knownBy(kept, asks, readAt);
  const elsewhere = answeredElsewhere(decisions, answers, kept);
  useEffect(() => {
    if (elsewhere.length > 0) note(elsewhere);
  }, [elsewhere, note]);

  const fleet = useFleet();
  const on = useAgentsOn(of.task?.id ?? null);
  const agents = "data" in fleet ? (fleet.data?.agents ?? []) : [];
  const askers = asked.map(({ agentId }) => agentId);
  const isOfTask = of.task !== null;
  const { all, usual } = receiversOf(agents, on, of.project, chosen?.id ?? null, askers, isOfTask);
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
  const total = decisions.length;
  const hasDecisions = total > 0;
  const isAnswered = hasDecisions && open.length === 0;
  const count =
    isAnswered && sending.length === 0
      ? "All answered"
      : `${total - open.length} of ${total} answered`;

  /** What was at hand when the person was through with it, so that none is until they go to one. */
  const [doneWith, setDoneWith] = useState<{ readonly hand: Hand | null } | null>(null);
  // The sheet keeps the last one, as half of it shows no other, until all is sent.
  const isThrough = stands !== "over" || sending.length === 0;
  const isDone = doneWith !== null && doneWith.hand === hand && isThrough;
  const current = isDone ? undefined : decisions.find(({ number }) => number === hand?.number);
  const latest = useRef(hand);
  useEffect(() => {
    latest.current = hand;
  }, [hand]);
  const later = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(later.current), []);
  const goTo = (number: number) => {
    clearTimeout(later.current);
    setDoneWith(null);
    onHand({ number, goes: true });
  };
  /** Goes to the next of `left` after decision `from`, or to none where that was the last. */
  const goOn = (from: number, left: readonly Decision[]) => {
    const next = left.find(({ number }) => number > from) ?? left[0];
    if (next === undefined) setDoneWith({ hand: latest.current });
    else goTo(next.number);
  };
  const isOpen = ({ shown }: Decision) => open.includes(shown);
  /** Goes on from `from` once its pick was seen, unless the person went elsewhere meanwhile. */
  const goOnSoon = (from: number) => {
    const left = decisions.filter((one) => one.number !== from && isOpen(one));
    clearTimeout(later.current);
    later.current = setTimeout(() => {
      if (latest.current?.number === from) goOn(from, left);
    }, SEEN_MS);
  };
  const acceptAll = () => {
    for (const { question, ...over } of recommended) give(question, over);
    const taken = new Set(recommended.map(({ question }) => question));
    goOn(
      0,
      decisions.filter((one) => isOpen(one) && !taken.has(one.question)),
    );
  };
  const sendAll = async () => {
    if (to === null) return;
    const came = await send({ address, to, sending, open });
    if (came.status === "refused" && came.isOther) onOther();
    if (came.status !== "none") return;
    setDoneWith({ hand: latest.current });
    if (asked.length > 0) onOther();
  };

  const sendNow = useRef<SendNow>(null);
  const onKeyDownCapture = (event: KeyboardEvent) => sendOn(event, sendNow.current);

  if (stands === "away") return null;
  const isOver = stands === "over";
  const line = (decision: Decision) => (
    <DecisionLine
      key={decision.question}
      decision={decision}
      answers={answers}
      onOpen={() => goTo(decision.number)}
    />
  );
  const step = (by: number) => {
    const at = decisions.findIndex((one) => one === current);
    const next = decisions[(at + by + total) % total];
    if (next !== undefined) goTo(next.number);
  };
  const whole = (decision: Decision) => {
    const { number, question, shown } = decision;
    return (
      <OneDecision
        // What it asks now may have been answered before, and is another then.
        key={`${question} ${shown}`}
        decision={decision}
        answers={answers}
        isDisabled={isSending}
        takesFocus={hand?.goes === true}
        {...(isOver &&
          total > 1 && {
            steps: (
              <span className="answers-steps">
                <IconButton
                  size="sm"
                  icon="chevron-left"
                  aria-label="The decision before"
                  onPress={() => step(-1)}
                />
                <IconButton
                  size="sm"
                  icon="chevron-right"
                  aria-label="The next decision"
                  onPress={() => step(1)}
                />
              </span>
            ),
          })}
        onShow={() => goTo(number)}
        onGive={(over) => {
          // It stays at hand while it is answered, where the first open one was so by itself.
          onHand({ number, goes: false });
          give(question, over);
        }}
        onDone={() => goOnSoon(number)}
      />
    );
  };
  const wrong = mistakes.map(({ number, question, says }) => (
    <p key={`${number} ${says}`} className="answers-said">
      {number === null
        ? `Something is wrong with what the page asks: ${says}.`
        : `${number}. ${question ?? "A decision"} can't be answered here: ${says}.`}
    </p>
  ));
  const accept = recommended.length > 0 && (
    <div>
      <Button size="sm" variant="quiet" isDisabled={isSending} onPress={acceptAll}>
        {recommended.length === total
          ? "Accept all recommendations"
          : recommended.length === 1
            ? "Accept the recommendation left"
            : `Accept the ${recommended.length} recommendations left`}
      </Button>
    </div>
  );
  const whom = (
    <>
      {all.length > 0 && !isPlain && (
        <div className={to === null ? undefined : "answers-folds"}>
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
        </div>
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
          This browser couldn't save your answers. They are lost when you close or reload this page.
        </p>
      )}
    </>
  );
  const isLeft = open.length > 0 || sending.length > 0;
  const closing = closedBy(asks, sending);
  const labelOf = (agent: string) => agents.find(({ id }) => id === agent)?.label ?? null;
  const foot = hasDecisions && (
    <>
      {whom}
      {sending.length > 0 && (
        <div className="answers-foot-part answers-folds">
          <Fates asked={asked} closing={closing} to={to?.id ?? null} labelOf={labelOf} />
        </div>
      )}
      <SendButton
        now={sendNow}
        to={to?.label ?? null}
        isDisabled={to === null || sending.length === 0}
        isPending={isSending}
        onSend={() => void sendAll()}
      />
    </>
  );
  const end =
    foot !== false && !isLeft && closing.length > 0 ? (
      <p className="answers-said">Nothing is left to answer here.</p>
    ) : (
      foot
    );
  if (!isOver) {
    return createPortal(
      <aside
        className="answers"
        aria-label="Your answers"
        onKeyDownCapture={onKeyDownCapture}
        style={width === null ? undefined : { inlineSize: width.width }}
      >
        {width?.edge}
        <div className="answers-top">
          <h2>Your answers</h2>
          {hasDecisions && (
            <span className="answers-count" role="status">
              {count}
            </span>
          )}
          <PanelCorner panel="your answers" onHide={onHide} />
        </div>
        <div className="answers-list">
          {decisions.map((one) => (one === current ? whole(one) : line(one)))}
          {accept}
          {wrong}
        </div>
        {end !== false && <div className="answers-foot">{end}</div>}
      </aside>,
      stands,
    );
  }
  const next = decisions.find(isOpen);
  return (
    <AnswerSheet
      room={room}
      hand={hand}
      onCover={onCover}
      onKeyDownCapture={onKeyDownCapture}
      count={hasDecisions ? count : "What this page asks can't be answered here"}
      opens={!hasDecisions ? "See why" : isAnswered ? "Your answers" : "Answer"}
      isReady={isAnswered && sending.length > 0}
      middle={
        !hasDecisions
          ? wrong
          : current !== undefined
            ? whole(current)
            : next !== undefined && (
                <Button variant="primary" onPress={() => goTo(next.number)}>
                  Go on answering
                </Button>
              )
      }
      rest={
        hasDecisions && (
          <>
            {decisions.filter((one) => one !== current).map(line)}
            {accept}
            {wrong}
          </>
        )
      }
      foot={end}
    />
  );
}

/** Sends the answers, or null while they can't be sent. */
type SendNow = (() => void) | null;

/** How long after the sheet came to a height it takes a press on what sends, in milliseconds. */
const CALM_MS = 1000;

/**
 * Sends the answers. In the sheet it may stand where the button was that brought that up, so a second
 * tap would send a draft unread: there it waits until the sheet has been still for a moment.
 */
function SendButton({
  now,
  to,
  isDisabled,
  isPending,
  onSend,
}: {
  /** Is given what a press on it does, for the key that sends, or null while it takes none. */
  now: RefObject<SendNow>;
  /** The label of the agent they go to, or null for none yet. */
  to: string | null;
  isDisabled: boolean;
  isPending: boolean;
  onSend: () => void;
}) {
  const height = use(HeightContext);
  const [isCalm, setCalm] = useState(height === null);
  useEffect(() => {
    if (height === null) return undefined;
    const timer = setTimeout(() => setCalm(true), CALM_MS);
    return () => {
      clearTimeout(timer);
      setCalm(false);
    };
  }, [height]);
  const isShown = height === null || height === "full";
  const canSend = isShown && isCalm && !isDisabled && !isPending;
  useImperativeHandle<SendNow, SendNow>(now, () => (canSend ? onSend : null));
  return (
    <Button
      {...SENDS}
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
