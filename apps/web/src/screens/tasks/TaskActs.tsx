import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { type SubmitEvent, useId, useState } from "react";
import type { TaskCommands } from "./commands.ts";
import type { TaskAgent } from "./sections.ts";
import type { ReadTask } from "./TaskPage.tsx";

/** How many open tasks are under it, at any depth: never fewer than are listed. */
const openUnder = ({ openBelow, openBelowCount }: ReadTask): number =>
  Math.max(openBelow.length, openBelowCount ?? 0);

export type CancelTaskProps = { task: ReadTask; commands: TaskCommands };

/**
 * Cancels the task with every open task under it, asking first, as everyone on them is told to
 * stop. It does what its dialog said as it opened, whatever comes after.
 */
export function CancelTask({ task, commands }: CancelTaskProps) {
  const { isPending, onCancel } = commands;
  const [asked, setAsked] = useState(task);
  const { card, openBelow } = asked;
  const under = openUnder(asked);
  const rest = under - openBelow.length;
  const subtasks = `${under} open subtask${under === 1 ? "" : "s"}`;
  return (
    <div className="task-actions">
      <ConfirmDialog
        trigger="Cancel task…"
        title="Cancel this task?"
        isDisabled={isPending}
        confirm={under === 0 ? "Cancel task" : `Cancel task and ${subtasks}`}
        destructive
        onOpen={() => setAsked(task)}
        onConfirm={() => onCancel(under > 0)}
        message={
          <div className="task-cancel">
            <p>
              {under === 0
                ? `\u201c${card.title}\u201d ends, and everyone on it is told to stop.`
                : `\u201c${card.title}\u201d ends with its ${subtasks}, and everyone on them is told to stop:`}
            </p>
            {under > 0 && (
              <ul>
                {openBelow.map(({ id, title }) => (
                  <li key={id}>{title}</li>
                ))}
                {rest > 0 && <li>{`and ${rest} more`}</li>}
              </ul>
            )}
          </div>
        }
      />
    </div>
  );
}

/** The longest note opening a task again takes, in bytes: the daemon refuses one longer in those. */
const NOTE_MAX = 4000;

type LastOn = { task: ReadTask; agents: readonly TaskAgent[] | undefined };

/**
 * The agent an ended task goes back to, if it is still there: the one its end took off it, else the
 * last to complete its part, else the last on it. An end is the last change to those it takes off,
 * so a finish that isn't first in `past` is one the task was opened again after.
 */
function lastOn({ task, agents }: LastOn): TaskAgent | undefined {
  const { past } = task;
  const [latest] = past;
  const last =
    latest?.endReason === "task_finished"
      ? latest
      : (past.find(({ endReason }) => endReason === "completed") ?? latest);
  return agents?.find(({ id }) => id === last?.agentId);
}

/** Says how to open an ended task again, once the agent it would go back to has gone. */
export function HowToOpenAgain({ task, agents }: LastOn) {
  if (agents === undefined || lastOn({ task, agents }) !== undefined) return null;
  const gone = task.past.length > 0 ? "The agent last on it has gone. " : "";
  return (
    <p className="task-why">
      {gone}To open it again, run <code>bazhen tasks reopen</code> with <code>--to</code> and an
      agent's name.
    </p>
  );
}

export type OpenAgainDialogProps = {
  /** The name of the agent it goes to. */
  to: string;
  isPending: boolean;
  /** Why the last send was refused, which leaves the form as it was. */
  refused: string | null;
  forgetRefusal: () => void;
  /** `note` is what was typed, trimmed; it may be empty. */
  onSend: (note: string) => void;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
};

/** Asks what should change in an ended task, and says whom it goes to. */
export function OpenAgainDialog({
  to,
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
          <p id={`${id}-hint`} className="task-hint">{`It goes to ${to}, last on it.`}</p>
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

/**
 * Opens an ended task again, with the last agent on it, asking what should change. The form stays
 * open if that agent goes meanwhile, with what was typed.
 */
export function OpenAgain({ task, agents, commands }: LastOn & { commands: TaskCommands }) {
  const { isPending, refused, forgetRefusal, onReopen } = commands;
  const [isOpen, setOpen] = useState(false);
  const [asked, setAsked] = useState<TaskAgent>();
  const last = lastOn({ task, agents });
  return (
    <>
      {last !== undefined && (
        <div className="task-actions">
          <Button
            isDisabled={isPending}
            onPress={() => {
              forgetRefusal();
              setAsked(last);
              setOpen(true);
            }}
          >
            Open again
          </Button>
        </div>
      )}
      {asked !== undefined && (
        <OpenAgainDialog
          to={asked.name}
          isPending={isPending}
          refused={refused}
          forgetRefusal={forgetRefusal}
          onSend={(note) =>
            onReopen({ agentId: asked.id, ...(note === "" ? {} : { note }) }, () => setOpen(false))
          }
          isOpen={isOpen}
          onOpenChange={setOpen}
        />
      )}
    </>
  );
}
