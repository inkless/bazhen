import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { type SubmitEvent, useId, useState } from "react";
import type { Pending, TaskCommands } from "./commands.ts";
import type { TaskAgent } from "./sections.ts";
import { SendDialog, useSendDialog } from "./SendDialog.tsx";
import { Problem, SendTo, useSendTo } from "./SendTo.tsx";
import type { ReadTask } from "./TaskPage.tsx";

/** How many open tasks are under it, at any depth: never fewer than are listed. */
const openUnder = ({ openBelow, openBelowCount }: ReadTask): number =>
  Math.max(openBelow.length, openBelowCount ?? 0);

/** Says why the task can't be marked done, while something under it is open. */
export const WhyNotDone = ({ id, task }: { id: string; task: ReadTask }) =>
  openUnder(task) > 0 && (
    <p id={id} className="task-why">
      Its open subtasks must finish before it can be marked done.
    </p>
  );

export type FinishTaskProps = {
  task: ReadTask;
  commands: TaskCommands;
  /** The id of the words that say why it can't be marked done. */
  whyNotDone: string;
};

/**
 * Ends the task, asking first, as everyone on it comes off it: marks it done, or cancels it with
 * every open task under it. A cancel does what its dialog said as it opened, whatever comes after.
 */
export function FinishTask({ task, commands, whyNotDone }: FinishTaskProps) {
  const { pending, onDone, onCancel } = commands;
  const [asked, setAsked] = useState(task);
  const isHeld = openUnder(task) > 0;
  const { card, openBelow } = asked;
  const under = openUnder(asked);
  const rest = under - openBelow.length;
  const subtasks = `${under} open subtask${under === 1 ? "" : "s"}`;
  return (
    <div className="task-actions">
      <ConfirmDialog
        trigger={
          <Button
            isPending={pending?.verb === "done"}
            isDisabled={isHeld || (pending !== null && pending.verb !== "done")}
            {...(isHeld ? { "aria-describedby": whyNotDone } : {})}
          >
            Mark done…
          </Button>
        }
        title="Mark this task done?"
        isDisabled={isHeld || pending !== null}
        confirm="Mark done"
        onConfirm={onDone}
        message={`\u201c${task.card.title}\u201d ends, and everyone on it comes off it.`}
      />
      <ConfirmDialog
        trigger="Cancel task…"
        title="Cancel this task?"
        isDisabled={pending !== null}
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

/** Why the last `verb` was refused, for its own form to say. */
const refusalOf = ({ refused }: TaskCommands, verb: Pending["verb"]) =>
  refused?.verb === verb ? refused.why : null;

export type AssignTaskProps = {
  agents: readonly TaskAgent[] | undefined;
  commands: TaskCommands;
};

/** Puts an agent on the task. A refusal is said under the field, and keeps who was picked. */
export function AssignTask({ agents, commands }: AssignTaskProps) {
  const { pending, forgetRefusal, onAssign } = commands;
  const refused = refusalOf(commands, "assign");
  const sendTo = useSendTo(agents);
  const { grant, pick } = sendTo;
  const id = useId();
  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (grant !== null) onAssign(grant, () => pick(""));
  };
  return (
    <form
      className="task-form task-assign"
      aria-label="Send to"
      onSubmit={submit}
      onChange={forgetRefusal}
    >
      <div className="task-assignee">
        <SendTo
          {...sendTo}
          isDisabled={pending !== null}
          refusal={refused === null ? undefined : id}
        />
        <Button
          type="submit"
          isPending={pending?.verb === "assign"}
          isDisabled={grant === null || (pending !== null && pending.verb !== "assign")}
        >
          Send
        </Button>
      </div>
      <Problem id={id} why={refused} />
    </form>
  );
}

/** Opens an ended task again: with the last agent on it, unless that one has gone or another is picked. */
export function OpenAgain({ task, agents, commands }: AssignTaskProps & { task: ReadTask }) {
  const { pending, forgetRefusal, onReopen } = commands;
  const lastDone = task.past.find(
    ({ endReason }) => endReason === "task_finished" || endReason === "completed",
  );
  const { open, key, dialog } = useSendDialog(forgetRefusal);
  return (
    <div className="task-actions">
      <Button isDisabled={pending !== null} onPress={open}>
        Open again
      </Button>
      <SendDialog
        key={key}
        title="Open again"
        asks="What should change?"
        isOptional
        maxLength={NOTE_MAX}
        first={(lastDone ?? task.past[0])?.agentId}
        agents={agents}
        isPending={pending !== null}
        refused={refusalOf(commands, "reopen")}
        forgetRefusal={forgetRefusal}
        onSend={(words, { agentId }, landed) => {
          const note = words.trim();
          onReopen({ agentId, ...(note === "" ? {} : { note }) }, landed);
        }}
        {...dialog}
      />
    </div>
  );
}
