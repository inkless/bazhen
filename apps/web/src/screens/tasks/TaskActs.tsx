import { Button } from "@bazhen/web-ui/Button.tsx";
import { ConfirmDialog } from "@bazhen/web-ui/ConfirmDialog.tsx";
import { type SubmitEvent, useId, useState } from "react";
import { AssigneeFields, Problem, useAssignee } from "./AssigneeFields.tsx";
import type { TaskCommands } from "./commands.ts";
import type { TaskAgent } from "./sections.ts";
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
 * Ends the task, asking first, as it can't be opened again: marks it done, or cancels it with every
 * open task under it. A cancel does what its dialog said as it opened, whatever comes after.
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
            variant="primary"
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
        message={`\u201c${task.card.title}\u201d ends, and everyone on it comes off it. It can't be opened again.`}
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

export type AssignTaskProps = {
  agents: readonly TaskAgent[] | undefined;
  commands: TaskCommands;
};

/** Puts an agent on the task. A refusal is said under the fields, and keeps what was picked. */
export function AssignTask({ agents, commands }: AssignTaskProps) {
  const { pending, refused, forgetRefusal, onAssign } = commands;
  const { grant, ...assignee } = useAssignee(agents, true);
  const id = useId();
  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (grant !== null) onAssign(grant, () => assignee.pickAgent(""));
  };
  return (
    <form
      className="task-form task-assign"
      aria-label="Assign"
      onSubmit={submit}
      onChange={forgetRefusal}
    >
      <AssigneeFields
        {...assignee}
        none="Choose an agent"
        isDisabled={pending !== null}
        refusal={refused === null ? undefined : id}
      >
        <Button
          type="submit"
          isPending={pending?.verb === "assign"}
          isDisabled={grant === null || (pending !== null && pending.verb !== "assign")}
        >
          Assign
        </Button>
      </AssigneeFields>
      <Problem id={id} why={refused} />
    </form>
  );
}
