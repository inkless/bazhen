import { type ApprovalDecision, type NoticeDevice, SendMessageRequest } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
import { type SubmitEvent, memo, useState } from "react";
import { type NeedActions, type NeedRow, useNeedActions } from "../../subjects/needs-you.ts";
import { waited } from "./waited.ts";

/** A reply goes as a message, so it is held to a message's length. */
const REPLY_MAX = SendMessageRequest.shape.body.maxLength ?? undefined;

/** What a refusal says when it carries no words of the daemon's. */
const FAILED = "That didn't go through.";

/** The daemon's words for why an action failed, read from the error the action rejected with. */
export function failureOf(error: unknown): string {
  if (typeof error !== "object" || error === null || !("problem" in error)) return FAILED;
  const { problem } = error;
  if (typeof problem !== "object" || problem === null || !("message" in problem)) return FAILED;
  return typeof problem.message === "string" ? problem.message : FAILED;
}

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
  const start = (next: Attempt) => {
    setAttempt(next);
    const settle = (failure: string | null) =>
      setAttempt((was) => (was === next ? { ...next, flying: false, failure } : was));
    next.run(next.key).then(
      () => settle(null),
      (error: unknown) => settle(failureOf(error)),
    );
  };
  const act = (label: string, run: (key: string) => Promise<void>) => {
    if (!pending) start({ label, key: actions.newKey(), run, row, flying: true, failure: null });
  };
  const retry = () => {
    if (current !== null) start({ ...current, row, flying: true, failure: null });
  };
  return { act, retry, pending, label: current?.label, failure: current?.failure ?? null };
}

/** What an approval asks to do: its command, else the file it acts on. */
function Detail({ row }: { row: NeedRow }) {
  const shown = row.detail?.command ?? row.detail?.path ?? null;
  if (shown === null) return null;
  return (
    <p className="need-detail">
      <code>{shown}</code>
    </p>
  );
}

/**
 * One row of what needs the person, with exactly the actions the daemon offers for it. An action
 * pressed stays pending until the view shows its row changed; a refusal shows on the row, with a
 * try again that can't do it twice.
 */
export const NeedRowView = memo(function NeedRowView({ row, now }: { row: NeedRow; now: number }) {
  const actions = useNeedActions();
  const { act, retry, pending, label, failure } = useAttempt(row, actions);
  const [replying, setReplying] = useState(false);
  const [text, setText] = useState("");
  const offers = (action: NeedRow["actions"][number]) => row.actions.includes(action);
  const notice = row.source === "notice";
  const subject = row.device?.name ?? row.summary;

  const button = (
    name: string,
    run: (key: string) => Promise<void>,
    variant: "secondary" | "quiet" = "secondary",
  ) => (
    <Button
      variant={variant}
      isPending={pending && label === name}
      isDisabled={pending && label !== name}
      onPress={() => act(name, run)}
    >
      {name}
    </Button>
  );
  const decide = (decision: ApprovalDecision) => (key: string) =>
    actions.answer(row.id, decision, key);
  const send = (event: SubmitEvent) => {
    event.preventDefault();
    act("Send reply", (key) => actions.reply(row.id, text, key));
  };

  return (
    <li className="need" data-need={row.id} aria-label={`${row.label}: ${subject}`}>
      <p className="need-line">
        <StatusChip tone={row.tone} label={row.label} />
        {row.agentLabel !== null && <span className="need-agent">{row.agentLabel}</span>}
        <span className="need-summary">{subject}</span>
        {row.device !== null && <span className="need-from">{pairedFrom(row.device)}</span>}
        <span className="need-waited">{waited(row.openedAt, now)}</span>
      </p>
      <Detail row={row} />
      <div className="need-actions">
        {offers("allow") && button("Allow", decide("allow"))}
        {offers("deny") && button("Deny", decide("deny"))}
        {offers("reply") && !replying && (
          <Button isDisabled={pending} onPress={() => setReplying(true)}>
            {row.kind === "undeliverable" ? "Reply with new text" : "Reply"}
          </Button>
        )}
        {offers("resend") && button("Send the message again", (key) => actions.resend(row.id, key))}
        {offers("dismiss") &&
          button(
            "Dismiss",
            (key) => (notice ? actions.dismissNotice(row.id, key) : actions.dismiss(row.id, key)),
            "quiet",
          )}
        {row.answersInTerminal && (
          <p className="need-note">Answer it in the agent&apos;s terminal.</p>
        )}
        {notice && !offers("dismiss") && row.device !== null && (
          <p className="need-note">
            Dismiss it on this machine with <code>bazhen devices dismiss {row.device.id}</code>
          </p>
        )}
      </div>
      {replying && (
        <form className="need-reply" onSubmit={send}>
          <label>
            Reply{" "}
            <textarea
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
          <Button variant="quiet" isDisabled={pending} onPress={() => setReplying(false)}>
            Cancel
          </Button>
        </form>
      )}
      {failure !== null && (
        <div className="need-failure" role="alert">
          <span>
            {label}: {failure}
          </span>
          <Button size="sm" onPress={retry}>
            Try again
          </Button>
        </div>
      )}
    </li>
  );
});

/** A closed row: what it was, and how it closed. */
export const ClosedRowView = memo(function ClosedRowView({ row }: { row: NeedRow }) {
  return (
    <li className="need need-closed" data-closed={row.id}>
      <StatusChip tone="neutral" label={row.label} />
      {row.agentLabel !== null && <span className="need-agent">{row.agentLabel}</span>}
      <span className="need-summary">{row.device?.name ?? row.summary}</span>
      {row.closeText !== null && <span className="need-waited">{row.closeText}</span>}
    </li>
  );
});
