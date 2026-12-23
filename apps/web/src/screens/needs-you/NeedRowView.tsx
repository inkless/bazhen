import { type ApprovalDecision, type NoticeDevice, SendMessageRequest } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import {
  type KeyboardEvent,
  type SubmitEvent,
  memo,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { navigate } from "../../shell/router.tsx";
import { useToast } from "../../shell/toasts.tsx";
import { type NeedActions, type NeedRow, useNeedActions } from "../../subjects/needs-you.ts";
import { typesText } from "../../shell/keys/match.ts";
import { alone } from "../row-keys.ts";
import { waited } from "./waited.ts";

/** A reply goes as a message, so it is held to a message's length. */
const REPLY_MAX = SendMessageRequest.shape.body.maxLength ?? undefined;

type Action = NeedRow["actions"][number];

/** The order a row's actions are drawn in; the first it offers is its primary one. */
const DRAWN: readonly Action[] = ["allow", "deny", "reply", "resend", "dismiss"];

/** What each button that acts at once is called. */
const NAMES = {
  allow: "Allow",
  deny: "Deny",
  resend: "Send the message again",
  dismiss: "Dismiss",
} as const;

/** The action each key takes on the row focus is on or in: the first of its own the row offers. */
const KEYS: Readonly<Record<string, readonly Action[]>> = {
  a: ["allow"],
  d: ["deny", "dismiss"],
  r: ["reply"],
};

/** The keys that act on the row focus is on or in. */
export const ROW_KEYS: ReadonlySet<string> = new Set(Object.keys(KEYS));

/** The presses that land where a pointer is; a key's or a screen reader's goes where focus is. */
const POINTED: ReadonlySet<string> = new Set(["mouse", "touch", "pen"]);

/** What a refusal says when it carries no words of the daemon's. */
const FAILED = "That didn't go through.";

/** The daemon's words for why an action failed, read from the error the action rejected with. */
export function failureOf(error: unknown): string {
  if (typeof error !== "object" || error === null || !("problem" in error)) return FAILED;
  const { problem } = error;
  if (typeof problem !== "object" || problem === null || !("message" in problem)) return FAILED;
  return typeof problem.message === "string" ? problem.message : FAILED;
}

/** Whom a row is about, for words away from it: its agent, else what it says, quoted. */
export const whose = (row: NeedRow): string =>
  row.agentLabel ?? `\u201c${row.device?.name ?? row.summary}\u201d`;

export const pairedFrom = (device: NoticeDevice): string =>
  device.address === null ? device.origin : `${device.origin} from ${device.address}`;

/**
 * One try of an action on a row, kept under its key so trying again can't do it twice. It is
 * pending while its request is in flight, whatever the row does meanwhile, and once it lands,
 * until the row it was made on changes, as the view says the daemon did it. A refusal stays
 * until it's tried again.
 */
interface Attempt {
  readonly label: string;
  readonly key: string;
  readonly run: (key: string) => Promise<void>;
  readonly row: NeedRow;
  readonly flying: boolean;
  readonly failure: string | null;
}

function useAttempt(row: NeedRow, actions: NeedActions) {
  const [attempt, setAttempt] = useState<Attempt | null>(null);
  const current =
    attempt !== null && (attempt.flying || attempt.failure !== null || attempt.row === row)
      ? attempt
      : null;
  const pending = current !== null && current.failure === null;
  const start = useCallback((next: Attempt) => {
    setAttempt(next);
    const settle = (failure: string | null) =>
      setAttempt((was) => (was === next ? { ...next, flying: false, failure } : was));
    next.run(next.key).then(
      () => settle(null),
      (error: unknown) => settle(failureOf(error)),
    );
  }, []);
  const act = (label: string, run: (key: string) => Promise<void>) => {
    if (!pending) start({ label, key: actions.newKey(), run, row, flying: true, failure: null });
  };
  useRefusalToast(current, row, start);
  return { act, pending, label: current?.label };
}

/**
 * Says a refused attempt in a toast that stays, naming whom its row is about, with a try again
 * under the same key, made on the row as it is then. It closes once the attempt is tried again or
 * replaced, or the row goes.
 */
function useRefusalToast(current: Attempt | null, row: NeedRow, start: (next: Attempt) => void) {
  const { show, close } = useToast();
  const latest = useRef(row);
  useEffect(() => {
    latest.current = row;
  }, [row]);
  const refused = current !== null && current.failure !== null ? current : null;
  useEffect(() => {
    if (refused === null) return undefined;
    const words = refused.failure;
    const key = show(`${refused.label} didn't go through for ${whose(refused.row)}.`, {
      failure: true,
      detail: words === null || words === FAILED ? undefined : words,
      action: {
        label: "Try again",
        onAction: () => start({ ...refused, row: latest.current, flying: true, failure: null }),
      },
    });
    return () => close(key);
  }, [refused, show, close, start]);
}

/** What an approval asks to do: its tool, then its command, else the file it acts on. */
function Detail({ row }: { row: NeedRow }) {
  const shown = row.detail?.command ?? row.detail?.path ?? null;
  if (row.detail === null || shown === null) return null;
  return (
    <pre className="need-detail">
      <span className="need-tool">{`${row.detail.tool}  `}</span>
      <code>{shown}</code>
    </pre>
  );
}

/** Where all of what a row is about can be read. No screen shows an undelivered message whole. */
function whereWhole(kind: string): string {
  if (kind === "approval")
    return "This request is cut short here. Read all of it in the agent's terminal before you allow it.";
  if (kind === "undeliverable")
    return "This message is cut short here. Whoever sent it has all of it.";
  return "This is cut short here. Read all of it in the agent's terminal.";
}

/** That the row doesn't show all of what it is about, so nobody allows what they haven't seen. */
function CutShort({ row }: { row: NeedRow }) {
  if (!row.summaryCut && (row.detail === null || row.detail.cut.length === 0)) return null;
  return <p className="need-cut">{whereWhole(row.kind)}</p>;
}

/** The one thing worth saying about a row besides its actions, if there is one. */
function Note({ row }: { row: NeedRow }) {
  if (row.answersInTerminal)
    return <p className="need-note">Answer it in the agent&apos;s terminal.</p>;
  if (row.source === "notice" && !row.actions.includes("dismiss") && row.device !== null) {
    return (
      <p className="need-note">
        Dismiss it on this machine with <code>bazhen devices dismiss {row.device.id}</code>
      </p>
    );
  }
  if (row.detail?.cwd != null)
    return <p className="need-note">{`Working directory ${row.detail.cwd}`}</p>;
  return null;
}

/**
 * One row of what needs the person, with exactly the actions the daemon offers for it. An action
 * pressed stays pending until the view shows its row changed; a refusal shows in a toast, with a
 * try again that can't do it twice, and the row offers its actions again. The row itself takes
 * focus from the list's keys, and Enter on it opens its agent's terminal, as its button does. A, D
 * and R press its buttons while focus is on it or in it, but for its reply's form; a held key's
 * repeats press nothing, as the next row may have focus by then. A click or tap presses nothing
 * while `early` says the row has only just moved.
 */
export const NeedRowView = memo(function NeedRowView({
  row,
  task,
  now,
  early,
}: {
  row: NeedRow;
  /** The title of the task its agent holds, where that is known to be one. */
  task: string | undefined;
  now: number;
  early: (id: string) => boolean;
}) {
  const actions = useNeedActions();
  const { act, pending, label } = useAttempt(row, actions);
  const [replying, setReplying] = useState(false);
  const [text, setText] = useState("");
  const card = useRef<HTMLLIElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (replying) field.current?.focus();
  }, [replying]);
  const offers = (action: Action) => row.actions.includes(action);
  const notice = row.source === "notice";
  const subject = row.device?.name ?? row.summary;

  const lead = DRAWN.find(offers);
  const variantOf = (action: Action) => (action === lead ? "primary" : "secondary");
  // Reply's button gives way to its form while replying.
  const acts = DRAWN.some((action) => offers(action) && !(action === "reply" && replying));
  const { agentId } = row;
  const open = agentId === null ? undefined : () => navigate({ name: "agent", id: agentId });
  const whereId = useId();
  const where = [
    row.project,
    row.agentShortLabel,
    row.device === null ? null : pairedFrom(row.device),
  ]
    .filter((part) => part !== null)
    .join(" \u00b7 ");

  const decide = (decision: ApprovalDecision) => (key: string) =>
    actions.answer(row.id, decision, key);
  const press: Readonly<Record<Action, () => void>> = {
    allow: () => act(NAMES.allow, decide("allow")),
    deny: () => act(NAMES.deny, decide("deny")),
    reply: () => {
      setReplying(true);
      field.current?.focus();
    },
    resend: () => act(NAMES.resend, (key) => actions.resend(row.id, key)),
    dismiss: () =>
      act(NAMES.dismiss, (key) =>
        notice ? actions.dismissNotice(row.id, key) : actions.dismiss(row.id, key),
      ),
  };
  const onPress = (action: Action) => (event: { pointerType: string }) => {
    if (POINTED.has(event.pointerType) && early(row.id)) return;
    press[action]();
  };
  const button = (action: Exclude<Action, "reply">) => (
    <Button
      variant={variantOf(action)}
      isPending={pending && label === NAMES[action]}
      isDisabled={pending && label !== NAMES[action]}
      onPress={onPress(action)}
    >
      {NAMES[action]}
    </Button>
  );
  const send = (event: SubmitEvent) => {
    event.preventDefault();
    act("Send reply", (key) => actions.reply(row.id, text, key));
  };
  const cancel = () => {
    setReplying(false);
    card.current?.focus();
  };
  const onKeyDown = (event: KeyboardEvent) => {
    const { key, target, currentTarget } = event;
    if (!alone(event) || !(target instanceof HTMLElement) || typesText(target)) return;
    if (key === "Enter" && target === currentTarget && open !== undefined) {
      event.preventDefault();
      open();
      return;
    }
    const action = Object.hasOwn(KEYS, key) ? KEYS[key]?.find(offers) : undefined;
    if (action === undefined || event.repeat || pending) return;
    if (target.closest(".need-reply") !== null) return;
    event.preventDefault();
    press[action]();
  };

  return (
    <li
      ref={card}
      className="need"
      data-need={row.id}
      aria-label={`${row.label}: ${subject}`}
      aria-describedby={where === "" ? undefined : whereId}
      tabIndex={-1}
      onKeyDown={onKeyDown}
    >
      <p className="need-meta">
        <StatusChip tone={row.tone} label={row.label} />
        {where !== "" && (
          <span className="need-where" id={whereId}>
            {where}
            {task !== undefined && (
              <>
                {" \u00b7 "}
                <bdi className="need-task">{task}</bdi>
              </>
            )}
          </span>
        )}
        <span className="need-waited">{waited(row.openedAt, now)}</span>
      </p>
      <h2 className="need-summary">{subject}</h2>
      <Detail row={row} />
      <Note row={row} />
      <CutShort row={row} />
      {(acts || open !== undefined) && (
        <div className="need-actions">
          {offers("allow") && button("allow")}
          {offers("deny") && button("deny")}
          {offers("reply") && !replying && (
            <Button variant={variantOf("reply")} isDisabled={pending} onPress={onPress("reply")}>
              {row.kind === "undeliverable" ? "Reply with new text" : "Reply"}
            </Button>
          )}
          {offers("resend") && button("resend")}
          {offers("dismiss") && button("dismiss")}
          {open !== undefined && (
            <Button variant="quiet" aria-label={`Open terminal, ${whose(row)}`} onPress={open}>
              Open terminal
            </Button>
          )}
        </div>
      )}
      {replying && (
        <form className="need-reply" onSubmit={send}>
          <label>
            Reply{" "}
            <textarea
              ref={field}
              value={text}
              maxLength={REPLY_MAX}
              onChange={(event) => setText(event.target.value)}
              rows={2}
            />
          </label>
          <Button
            type="submit"
            variant="primary"
            isPending={pending && label === "Send reply"}
            isDisabled={text.trim() === ""}
          >
            Send reply
          </Button>
          <Button variant="quiet" isDisabled={pending} onPress={cancel}>
            Cancel
          </Button>
        </form>
      )}
    </li>
  );
});

/**
 * A closed row: how it closed, and what it was; and an undo where the daemon says its viewer may
 * open it again, as after a dismissal, pending until the row leaves the closed rows.
 */
export const ClosedRowView = memo(function ClosedRowView({ row }: { row: NeedRow }) {
  const actions = useNeedActions();
  const { act, pending } = useAttempt(row, actions);
  return (
    <li className="need-closed" data-closed={row.id}>
      {row.closeText !== null && <b className="need-closed-how">{`\u2713 ${row.closeText}`}</b>}
      <span className="need-closed-what">{row.device?.name ?? row.summary}</span>
      {row.reopenable && (
        <Button
          variant="quiet"
          size="sm"
          aria-label={`Undo: ${row.closeText ?? "closed"}, ${row.device?.name ?? row.summary}`}
          isPending={pending}
          onPress={() => act("Undo", (key) => actions.reopen(row.id, key))}
        >
          Undo
        </Button>
      )}
    </li>
  );
});
