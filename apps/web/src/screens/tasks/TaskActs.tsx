import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { Menu } from "@bazhen/web-ui/Menu.tsx";
import { type SubmitEvent, useId, useState } from "react";
import { taskName } from "../../subjects/tasks.ts";
import type { TaskCommands } from "./commands.ts";
import type { ReadTask } from "./TaskPage.tsx";

/** How many open tasks are under it, at any depth: never fewer than are listed. */
const openUnder = ({ openBelow, openBelowCount }: ReadTask): number =>
  Math.max(openBelow.length, openBelowCount ?? 0);

type CancelDialogProps = {
  /** The task as it was when the dialog was opened. */
  asked: ReadTask;
  isPending: boolean;
  onCancel: TaskCommands["onCancel"];
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
};

/**
 * Cancels the task with every open task under it, asking first, as everyone on them is told to
 * stop. It does what it said as it opened, whatever comes after.
 */
function CancelDialog({ asked, isPending, onCancel, ...opening }: CancelDialogProps) {
  const { card, openBelow } = asked;
  const under = openUnder(asked);
  const rest = under - openBelow.length;
  const subtasks = `${under} open subtask${under === 1 ? "" : "s"}`;
  return (
    <ConfirmDialog
      {...opening}
      title="Cancel this task?"
      isDisabled={isPending}
      confirm={under === 0 ? "Cancel task" : `Cancel task and ${subtasks}`}
      destructive
      onConfirm={() => onCancel(under > 0)}
      message={
        <div className="task-cancel">
          <p>
            {under === 0
              ? `\u201c${taskName(card)}\u201d ends, and everyone on it is told to stop.`
              : `\u201c${taskName(card)}\u201d ends with its ${subtasks}, and everyone on them is told to stop:`}
          </p>
          {under > 0 && (
            <ul>
              {openBelow.map((each) => (
                <li key={each.id}>{taskName(each)}</li>
              ))}
              {rest > 0 && <li>{`and ${rest} more`}</li>}
            </ul>
          )}
        </div>
      }
    />
  );
}

/** The longest note opening a task again takes, in bytes: the daemon refuses one longer in those. */
const NOTE_MAX = 4000;

export type OpenAgainDialogProps = {
  isPending: boolean;
  /** Why the last send was refused, which leaves the form as it was. */
  refused: string | null;
  forgetRefusal: () => void;
  /** `note` is what was typed, trimmed; it may be empty. */
  onSend: (note: string) => void;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
};

/**
 * Asks what should change in an ended task, and says who gets it. It names no agent: only the daemon
 * knows, as it opens the task, whether the last one can still take it.
 */
export function OpenAgainDialog({
  isPending,
  refused,
  forgetRefusal,
  onSend,
  isOpen,
  onOpenChange,
}: OpenAgainDialogProps) {
  const id = useId();
  const submit = (event: SubmitEvent<HTMLFormElement>) => {
    event.preventDefault();
    const typed = new FormData(event.currentTarget).get("note");
    if (!isPending) onSend(typeof typed === "string" ? typed.trim() : "");
  };
  return (
    <Dialog
      title="Open again"
      width="wide"
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isDismissable={!isPending}
      headAction={
        <Button isDisabled={isPending} onPress={() => onOpenChange(false)}>
          Cancel
        </Button>
      }
      actions={
        <Button type="submit" form={id} variant="primary" isPending={isPending}>
          Send
        </Button>
      }
    >
      <form id={id} className="task-form" onSubmit={submit} onChange={forgetRefusal}>
        <div className="task-field">
          <label className="task-field">
            <span>What should change?</span>
            <textarea
              name="note"
              autoFocus
              maxLength={NOTE_MAX}
              readOnly={isPending}
              aria-describedby={refused === null ? `${id}-hint` : `${id}-refusal ${id}-hint`}
              rows={5}
            />
          </label>
          <p id={`${id}-hint`} className="task-hint">
            It goes back to the agent last on it. If that agent has gone or has another task, it
            opens with no one on it.
          </p>
        </div>
        {refused !== null && (
          <p id={`${id}-refusal`} className="task-problem" role="alert">
            {refused}
          </p>
        )}
      </form>
    </Dialog>
  );
}

const CANCEL = { id: "cancel", label: "Cancel task…" };
const AGAIN = { id: "again", label: "Open again" };

/**
 * The menu of what can be done to a task: cancel an open one, or open an ended one again, each
 * asking first. A dialog closes once the task has moved on under it, and focus goes back to the menu.
 */
export function TaskActs({ task, commands }: { task: ReadTask; commands: TaskCommands }) {
  const { isPending, refused, forgetRefusal, onCancel, onReopen } = commands;
  const [asking, setAsking] = useState<string | null>(null);
  const [asked, setAsked] = useState(task);
  const act = task.card.state === "open" ? CANCEL : AGAIN;
  if (asking !== null && asking !== act.id) setAsking(null);
  const opening = ({ id }: typeof act) => ({
    isOpen: asking === id,
    onOpenChange: (isOpen: boolean) => setAsking(isOpen ? id : null),
  });
  return (
    <>
      <Menu
        trigger={<IconButton icon="ellipsis" aria-label="More" />}
        placement="bottom end"
        items={[{ ...act, isDisabled: isPending }]}
        onAction={(id) => {
          setAsked(task);
          forgetRefusal();
          setAsking(id);
        }}
      />
      <CancelDialog {...opening(CANCEL)} asked={asked} isPending={isPending} onCancel={onCancel} />
      <OpenAgainDialog
        {...opening(AGAIN)}
        isPending={isPending}
        refused={refused}
        forgetRefusal={forgetRefusal}
        onSend={(note) => onReopen(note === "" ? {} : { note }, () => setAsking(null))}
      />
    </>
  );
}
