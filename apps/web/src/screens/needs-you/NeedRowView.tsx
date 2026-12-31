import { Button } from "@bazhen/web-ui/Button.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { Fragment, type ReactNode, memo, useId } from "react";
import { flushSync } from "react-dom";
import { useProjectName } from "../../shell/project.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
import { AgentLabel, saidAgent } from "../../subjects/agent-name.tsx";
import type { AskedPageRow } from "../../subjects/asked-pages.ts";
import type { HeldTask } from "../../subjects/fleet.ts";
import { type NeedRow, useNeedActions } from "../../subjects/needs-you.ts";
import { taskName } from "../../subjects/tasks.ts";
import { SENDS, sendOn } from "../send-key.ts";
import { CopyWords, EndedWhy, whyOver } from "./CardOver.tsx";
import { Claim, CutShort, Detail, Note, Said, SaidOnce } from "./CardSays.tsx";
import { PageCard } from "./PageCard.tsx";
import { Question } from "./Question.tsx";
import { leftOpen } from "./asked-text.ts";
import { ACTIONS, type Action, DRAWN } from "./card-actions.ts";
import { isBox, pressOnCard } from "./card-keys.ts";
import { quoted, titleOf } from "./card-kinds.tsx";
import { useAttempt } from "./use-attempt.ts";
import { useNeedCard } from "./use-need-card.tsx";
import { ago, becomesNo, waited } from "./waited.ts";
import "../tasks/task-page.css";

/** The presses that land where a pointer is; a key's or a screen reader's goes where focus is. */
const POINTED: ReadonlySet<string> = new Set(["mouse", "touch", "pen"]);

/**
 * One row of what needs the person, with exactly the actions the daemon offers for it. An action
 * pressed stays pending until the view shows its row changed; a refusal shows in a toast, with a
 * try again that can't do it twice, and the row offers its actions again. The row itself takes
 * focus from the list's keys, and Enter on it opens its agent's terminal, as its button does. A, D
 * and R press its buttons while focus is on it or in it, but on its reply's own, where R alone does;
 * a held key's repeats press nothing, as the next row may have focus by then. A click or tap presses
 * nothing while `early` says the row has only just moved.
 *
 * A question's reply has its box from the start, which takes no focus until the person gives it;
 * R goes into it and Escape back to the row. Its words are kept as drafts are. A row that has
 * `ended` under them says so, and offers them to copy or discard: were it to go, focus would pass
 * to the next row, and the letters still being typed would press that one's buttons. An answer no
 * word came back of may have arrived, and the row says that too, so nobody sends it twice.
 *
 * Where a question offers answers, one is picked above that box and sent by Send, with what is
 * written there below it as one text; 1 to 4 pick one and go on to Send. A pick is kept as words
 * are. Several that a harness asks at once have a list and a box each and are sent as one, once
 * each has an answer; 1 to 4 go on to the next that has none. Enter with ⌘ or Ctrl does what Send
 * does, from the row, its answers and its box, and never what another button does. A reason goes by
 * it from its box alone.
 *
 * A question about a page is answered there: it has what the page asks and the way to it, and a box
 * only once the person wants to answer all of it in their own words.
 *
 * A denial's reason has the same box, once asked for: while it shows, the row offers only to deny
 * with it, by its own button, so no key or button answers the request without the words written.
 * The daemon closes the item before it says whether the agent was given them, so the row stays
 * till then, and after it where the agent may not have been.
 */
export const NeedRowView = memo(function NeedRowView({
  row,
  ended,
  task,
  page,
  now,
  early,
}: {
  row: NeedRow;
  /** It is open no more, and is drawn for the words in its box. */
  ended: boolean;
  /** The task its agent holds, where that is known to be one. */
  task: HeldTask | undefined;
  /** What the page asks that it is about, where it is about one. */
  page?: AskedPageRow | undefined;
  now: number;
  early: (id: string) => boolean;
}) {
  const card = useNeedCard(row, ended, page);
  const { answers, asks, boxed, denies, offers, open, over, pending, press, questions } = card;
  const { reply, sending, several, takesWords, unsent } = card;
  const reasoning = denies && boxed;
  const project = useProjectName()(row.project);

  const lead = DRAWN.find(offers);
  const variantOf = (action: Action) =>
    page !== undefined ? "quiet" : action === lead ? "primary" : "secondary";
  const whereId = useId();
  const taskId = useId();
  const noId = useId();
  const no = row.refusesAt === null || ended ? null : becomesNo(row.refusesAt, now);
  const where = [
    project,
    row.agentShortLabel === null ? null : <AgentLabel key="agent" label={row.agentShortLabel} />,
  ].filter((part) => part !== null);
  const described = [
    where.length === 0 ? [] : whereId,
    task === undefined ? [] : taskId,
    no === null ? [] : noId,
  ]
    .flat()
    .join(" ");

  const inPlace = (event: { pointerType: string }) =>
    !POINTED.has(event.pointerType) || !early(row.id);
  const button = (action: Action) => {
    const { name } = ACTIONS[action];
    return (
      <Button
        key={action}
        variant={action === "dismiss" && boxed ? "quiet" : variantOf(action)}
        isPending={card.isDoing(name)}
        isDisabled={pending && !card.isDoing(name)}
        onPress={(event) => {
          if (inPlace(event)) press(action);
        }}
      >
        {name}
      </Button>
    );
  };
  /** Beside what answers the question itself, dismissing it comes last. */
  const isLast = boxed || page !== undefined;
  const toPage = (asked: AskedPageRow) => (
    <Button
      variant={boxed ? "quiet" : "primary"}
      onPress={(event) => {
        if (inPlace(event)) card.openPage(asked);
      }}
    >
      Open the page
    </Button>
  );
  const settling = DRAWN.filter((action) => offers(action) && ACTIONS[action].settles);
  const others = DRAWN.filter(
    (action) =>
      offers(action) &&
      !(ACTIONS[action].settles || action === "reply" || (action === "dismiss" && isLast)),
  );

  return (
    <li
      ref={card.element}
      className="need"
      data-choices={questions.some(({ options }) => options.length > 0) || several || undefined}
      data-need={row.id}
      data-page={page !== undefined || undefined}
      aria-label={`${row.label}: ${titleOf(row)}`}
      aria-describedby={described === "" ? undefined : described}
      tabIndex={-1}
      {...card.focus}
      // From the card itself, a reason's button would be a Deny pressed out of its sight.
      onKeyDownCapture={(event) =>
        sendOn(event, card.canSend && (!denies || isBox(event.target)) ? card.send : null)
      }
      onKeyDown={(event) =>
        pressOnCard(event, {
          questions,
          answers,
          takesWords,
          isPending: pending,
          isReasoning: reasoning,
          offers,
          press,
          write: card.write,
          open,
          // Drawn at once, as Send takes no focus while there is nothing to send.
          pick: (next, at) => flushSync(() => card.pick(next, at)),
          focusCard: () => card.element.current?.focus(),
          focusSend: () => card.sender.current?.focus(),
          focusQuestion: card.focusOn,
        })
      }
    >
      <p className="need-meta">
        <StatusChip tone={row.tone} label={row.label} />
        {where.length > 0 && (
          <span className="need-where" id={whereId}>
            {dotted(where)}
          </span>
        )}
        {row.agentPlace === "elsewhere" && <RemoteTag />}
        <span className="need-waited">{waited(row.openedAt, now)}</span>
      </p>
      {!several && <Said row={row} />}
      {task !== undefined && (
        <p className="need-task" id={taskId}>
          Task{" "}
          <RouteLink to={taskRoute(task.taskId, task.shortId)} className="task-link">
            <bdi>{taskName(task)}</bdi>
          </RouteLink>
        </p>
      )}
      {card.kind.under}
      <Detail row={row} />
      <Claim row={row} />
      <Note row={row} />
      {no !== null && (
        <p className="need-note" id={noId}>
          {no}
        </p>
      )}
      <CutShort row={row} />
      {page !== undefined && <PageCard page={page} />}
      {(boxed || questions.length > 0) &&
        answers.map((answered, at) => (
          <Question
            // An item's questions never change places, and have no id of their own.
            key={at}
            ask={questions[at]}
            at={at}
            several={several}
            name={titleOf(row)}
            answered={answered}
            label={
              several || row.agentLabel === null ? (
                reply
              ) : (
                <>
                  {reply} to <AgentLabel label={row.agentLabel} />
                </>
              )
            }
            maxLength={card.maxLength(at)}
            boxed={boxed}
            isDisabled={!takesWords || card.isFixed}
            isFixed={card.isFixed}
            onPick={(next) => {
              if (!early(row.id)) card.pick(next, at);
            }}
            onWrite={(words) => card.type(words, at)}
          />
        ))}
      {over && (
        <p className="need-over" role="alert">
          {ended ? (
            <EndedWhy id={row.id} outcome={card.outcome} unsent={unsent} denies={denies} />
          ) : (
            whyOver(false, card.outcome, unsent, denies)
          )}
        </p>
      )}
      {(boxed || DRAWN.some(offers) || open !== undefined) && (
        <div className="need-actions">
          {page !== undefined && !boxed && toPage(page)}
          {!reasoning && settling.map(button)}
          {denies && offers("deny") && !boxed && (
            <Button
              variant="quiet"
              isDisabled={pending}
              onPress={(event) => {
                if (inPlace(event)) card.write(0);
              }}
            >
              Deny with a reason
            </Button>
          )}
          {offers("reply") && !boxed && (
            <Button
              variant={variantOf("reply")}
              isDisabled={pending}
              onPress={(event) => {
                if (inPlace(event)) press("reply");
              }}
            >
              {card.kind.reply ?? ACTIONS.reply.name}
            </Button>
          )}
          {boxed && !over && (
            <Button
              ref={card.sender}
              {...SENDS}
              data-reply=""
              variant={
                denies || lead === undefined || page !== undefined ? "primary" : variantOf("reply")
              }
              isPending={sending}
              isDisabled={!sending && !card.canSend}
              onPress={(event) => {
                if (inPlace(event)) card.send();
              }}
            >
              {denies ? ACTIONS.deny.name : "Send"}
            </Button>
          )}
          {several && boxed && !over && (
            <span className="need-left" role="status">
              {leftOpen(answers)}
            </span>
          )}
          {boxed && !over && !asks && (
            <Button data-reply="" variant="quiet" isDisabled={pending} onPress={card.cancel}>
              Cancel
            </Button>
          )}
          {page !== undefined && boxed && toPage(page)}
          {over && unsent !== "nothing" && <CopyWords text={card.answer} />}
          {others.map(button)}
          {open !== undefined && (
            <Button
              variant="quiet"
              aria-label={`Open terminal, ${row.agentLabel === null ? quoted(row) : saidAgent(row.agentLabel)}`}
              onPress={open}
            >
              Open terminal
            </Button>
          )}
          {offers("dismiss") && isLast && button("dismiss")}
          {over && ended && unsent !== "nothing" && (
            <Button
              data-reply=""
              variant="quiet"
              onPress={(event) => {
                if (inPlace(event)) card.discard();
              }}
            >
              Discard
            </Button>
          )}
        </div>
      )}
    </li>
  );
});

/** The parts there are, as one line. */
const dotted = (parts: readonly ReactNode[]) =>
  parts.map((part, at) => (
    // A row's parts never change places, and have no id of their own.
    <Fragment key={at}>
      {at > 0 && " \u00b7 "}
      {part}
    </Fragment>
  ));

/**
 * A closed row: how it closed, and what it was; and an undo where the daemon says its viewer may
 * open it again, as after a dismissal, pending until the row leaves the closed rows.
 */
export const ClosedRowView = memo(function ClosedRowView({
  row,
  now,
}: {
  row: NeedRow;
  now: number;
}) {
  const actions = useNeedActions();
  const project = useProjectName()(row.project);
  const { act, pending } = useAttempt(row, actions);
  return (
    <li className="need-closed" data-closed={row.id}>
      {row.closeText !== null && (
        <b className="need-closed-how" data-unanswered={row.unanswered || undefined}>
          {`${row.unanswered ? "\u2013" : "\u2713"} ${row.closeText}`}
        </b>
      )}
      <span className="need-closed-what">
        <SaidOnce row={row} />
      </span>
      <span className="need-closed-where">
        {dotted(
          [
            project,
            row.agentShortLabel === null ? null : (
              <AgentLabel key="agent" label={row.agentShortLabel} />
            ),
            row.closedAt === null ? null : ago(row.closedAt, now),
          ].filter((part) => part !== null),
        )}
      </span>
      {row.reopenable && (
        <Button
          variant="quiet"
          size="sm"
          aria-label={`Undo: ${row.closeText ?? "closed"}, ${titleOf(row)}`}
          isPending={pending}
          onPress={() => act("Undo", (key) => actions.reopen(row.id, key))}
        >
          Undo
        </Button>
      )}
    </li>
  );
});
