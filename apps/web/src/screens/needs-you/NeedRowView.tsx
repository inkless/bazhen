import { Button } from "@bazhen/web-ui/Button.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { Fragment, type ReactNode, memo, useId } from "react";
import { LIST_KEY_TABLE, type ListKeyRow } from "../../shell/keys/table.ts";
import { type PartKeys, partChord, usePart } from "../../shell/keys/part.ts";
import { useProjectName } from "../../shell/project.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { RemoteTag } from "../../subjects/RemoteTag.tsx";
import { AgentLabel, saidAgent } from "../../subjects/agent-name.tsx";
import type { AskedPageRow } from "../../subjects/asked-pages.ts";
import type { HeldTask } from "../../subjects/fleet.ts";
import { type NeedRow, useNeedActions } from "../../subjects/needs-you.ts";
import { taskName } from "../../subjects/tasks.ts";
import { CopyWords, EndedWhy, whyOver } from "./CardOver.tsx";
import { Claim, CutShort, Detail, Note, Said, SaidOnce } from "./CardSays.tsx";
import { PageCard } from "./PageCard.tsx";
import { Question } from "./Question.tsx";
import { leftOpen } from "./asked-text.ts";
import { ACTIONS, type Action, DRAWN } from "./card-actions.ts";
import { cardKeys, keyedActions } from "./card-keys.ts";
import { quoted, titleOf } from "./card-kinds.tsx";
import { type CardPlace, IN_LIST } from "./card-place.ts";
import { CARD, LINK, PAGE } from "./card-stops.ts";
import { useAttempt } from "./use-attempt.ts";
import { useNeedCard } from "./use-need-card.tsx";
import { ago, becomesNo, waited } from "./waited.ts";
import "../tasks/task-page.css";

/** The presses that land where a pointer is; a key's or a screen reader's goes where focus is. */
const POINTED: ReadonlySet<string> = new Set(["mouse", "touch", "pen"]);

/**
 * One row of what needs the person, with exactly the actions the daemon offers for it. An action
 * pressed stays pending until the view shows its row changed; a refusal shows in a toast, with a
 * try again that can't do it twice, and the row offers its actions again. What its keys do is in
 * `card-keys.ts`: its buttons say theirs, and what focus can go to has a `data-stop`. A click or tap
 * presses nothing while `early` says the row has only just moved.
 *
 * A question's reply has its box from the start, which takes no focus until the person gives it. Its
 * words are kept as drafts are. A row that has `ended` under them says so, and offers them to copy or
 * discard: were it to go, focus would pass to the next row, and the letters still being typed would
 * press that one's buttons. An answer no word came back of may have arrived, and the row says that
 * too, so nobody sends it twice.
 *
 * Where a question offers answers, one is picked above that box and sent by Send, with what is
 * written there below it as one text. A pick is kept as words are, but goes with its question where no
 * words are beside it: it was one of those offered. Several that a harness asks at once
 * have a list and a box each and are sent as one, once each has an answer.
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
  place = IN_LIST,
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
  /** What it leaves to where it stands. */
  place?: CardPlace;
}) {
  const card = useNeedCard(row, ended, page);
  const { answers, boxed, denies, offers, over, pending, press, questions } = card;
  const { reasoning, reply, sending, several, takesWords, unsent } = card;
  const open = place.saysAgent ? card.open : undefined;
  const keys = usePart((stop, on) =>
    keysAt(
      place,
      cardKeys(card, on === card.element.current ? CARD : on.matches("a") ? LINK : stop),
    ),
  );
  const hint = (key: ListKeyRow["id"]) => (place.takes(key) ? { kbd: partChord(key) } : {});
  const keyed = keyedActions(card);
  const project = useProjectName()(row.project);

  const lead = DRAWN.find(offers);
  const variantOf = (action: Action) =>
    page !== undefined ? "quiet" : action === lead ? "primary" : "secondary";
  const whereId = useId();
  const taskId = useId();
  const noId = useId();
  const no = row.refusesAt === null || ended ? null : becomesNo(row.refusesAt, now);
  const whose = [
    project,
    row.agentShortLabel === null ? null : <AgentLabel key="agent" label={row.agentShortLabel} />,
  ].filter((part) => part !== null);
  const where = place.saysAgent ? whose : [];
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
    const { name, key, settles } = ACTIONS[action];
    return (
      <Button
        key={action}
        data-stop={action}
        {...(key !== undefined && keyed.get(key) === action && hint(key))}
        variant={action === "dismiss" && boxed ? "quiet" : variantOf(action)}
        isPending={card.isDoing(name)}
        isDisabled={pending && !card.isDoing(name)}
        onPress={(event) => {
          if (inPlace(event)) press(action);
        }}
      >
        {settles && card.isKept ? `${name}, without your words` : name}
      </Button>
    );
  };
  /** Beside what answers the question itself, dismissing it comes last. */
  const isLast = boxed || page !== undefined;
  const toPage = (openPage: () => void) => (
    <Button
      data-stop={PAGE}
      {...hint("need.asked-page")}
      variant={boxed ? "quiet" : "primary"}
      onPress={(event) => {
        if (inPlace(event)) openPage();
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
      data-numbered={place.takes("answer.pick") || undefined}
      data-page={page !== undefined || undefined}
      aria-label={`${row.label}: ${titleOf(row)}`}
      aria-describedby={described === "" ? undefined : described}
      tabIndex={-1}
      {...card.focus}
      data-begin={card.begin}
      {...keys.part}
    >
      <p className="need-meta">
        <StatusChip tone={row.tone} label={row.label} />
        {where.length > 0 && (
          <span className="need-where" id={whereId}>
            {dotted(where)}
          </span>
        )}
        {place.saysAgent && row.agentPlace === "elsewhere" && <RemoteTag />}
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
              several || row.agentLabel === null || !place.saysAgent ? (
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
          {card.openPage && !boxed && toPage(card.openPage)}
          {!reasoning && settling.map(button)}
          {denies && offers("deny") && !boxed && (
            <Button
              data-stop="write"
              {...hint("answer.write")}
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
              data-stop="write"
              {...hint("answer.write")}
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
              data-stop="send"
              {...hint("answer.send")}
              variant={
                denies || lead === undefined || page !== undefined ? "primary" : variantOf("reply")
              }
              isPending={sending}
              isDisabled={!sending && !card.canSend}
              onPress={(event) => {
                if (inPlace(event)) card.send();
              }}
            >
              {!denies
                ? "Send"
                : unsent === "nothing"
                  ? ACTIONS.deny.name
                  : "Deny, with your words"}
            </Button>
          )}
          {several && boxed && !over && (
            <span className="need-left" role="status">
              {leftOpen(answers)}
            </span>
          )}
          {card.cancel !== undefined && (
            <Button data-stop="cancel" variant="quiet" isDisabled={pending} onPress={card.cancel}>
              Cancel
            </Button>
          )}
          {card.openPage && boxed && toPage(card.openPage)}
          {over && unsent !== "nothing" && <CopyWords text={card.answer} />}
          {others.map(button)}
          {open !== undefined && (
            <Button data-stop="terminal" {...hint("need.terminal")} variant="quiet" onPress={open}>
              Open terminal
              <span className="visually-hidden">
                {`, ${row.agentLabel === null ? quoted(row) : saidAgent(row.agentLabel)}`}
              </span>
            </Button>
          )}
          {offers("dismiss") && isLast && button("dismiss")}
          {over && ended && unsent !== "nothing" && (
            <Button
              data-stop="discard"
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

/** What the keys do on a card, less those `place` has it leave alone. */
const keysAt = (place: CardPlace, keys: PartKeys<ListKeyRow["id"]>): PartKeys => {
  const all: PartKeys = keys;
  const taken = LIST_KEY_TABLE.filter(({ id }) => place.takes(id));
  return Object.fromEntries(taken.map(({ id }) => [id, all[id]]));
};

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
          data-stop="undo"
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
