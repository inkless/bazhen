import { NewTaskBrief, NewTaskTitle } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { type SubmitEvent, useId, useState } from "react";
import { navigateFromHere } from "../../shell/router.tsx";
import { type TaskAsked, useTaskActions } from "../../subjects/task.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { AssigneeFields, Problem, useAssignee } from "./AssigneeFields.tsx";
import { useTryKey } from "./commands.ts";
import type { TaskAgent } from "./sections.ts";

const TITLE_MAX = NewTaskTitle.maxLength ?? undefined;
const BRIEF_MAX = NewTaskBrief.maxLength ?? undefined;

/** The fleet's agents, one of which may be given the task; left out while they can't be read. */
type Agents = { agents: readonly TaskAgent[] | undefined };

/** The button that makes a task, and its dialog. Each opening starts from an empty form. */
export function NewTask({ agents }: Agents) {
  const [{ isOpen, count }, setOpening] = useState({ isOpen: false, count: 0 });
  return (
    <>
      <Button icon="plus" onPress={() => setOpening({ isOpen: true, count: count + 1 })}>
        New task
      </Button>
      <NewTaskDialog
        key={count}
        agents={agents}
        isOpen={isOpen}
        onOpenChange={(open) => setOpening({ isOpen: open, count })}
      />
    </>
  );
}

/** Asks for the task, one at a time, and opens its page. A refusal leaves the form as it was. */
function useCreate(onMade: () => void) {
  const actions = useTaskActions();
  const tries = useTryKey(() => actions.newKey());
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const create = (asked: TaskAsked) => {
    if (pending) return;
    setPending(true);
    setRefused(null);
    const go = navigateFromHere();
    actions.create(asked, tries.keyFor(asked)).then(
      (id) => {
        onMade();
        go({ name: "task", id });
      },
      (error: unknown) => {
        tries.failed(error);
        setRefused(failureOf(error));
        setPending(false);
      },
    );
  };
  return { create, pending, refused, forgetRefusal: () => setRefused(null) };
}

type NewTaskDialogProps = Agents & { isOpen: boolean; onOpenChange: (isOpen: boolean) => void };

export function NewTaskDialog({ agents, isOpen, onOpenChange }: NewTaskDialogProps) {
  const id = useId();
  const [title, setTitle] = useState("");
  const [brief, setBrief] = useState("");
  const { grant, ...assignee } = useAssignee(agents, isOpen);
  const { create, pending, refused, forgetRefusal } = useCreate(() => onOpenChange(false));
  const refusal = refused === null ? undefined : `${id}-refusal`;
  // Never made for no one while an agent is picked and its role isn't known.
  const canCreate =
    title.trim() !== "" && brief.trim() !== "" && (assignee.agentId === "" || grant !== null);
  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (!canCreate) return;
    create({ title: title.trim(), brief, ...(grant === null ? {} : { assign: grant }) });
  };
  return (
    <Dialog
      title="New task"
      width="wide"
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isDismissable={!pending}
      headAction={
        <Button isDisabled={pending} onPress={() => onOpenChange(false)}>
          Cancel
        </Button>
      }
      actions={
        <Button
          type="submit"
          form={id}
          variant="primary"
          isPending={pending}
          isDisabled={!canCreate}
        >
          Create task
        </Button>
      }
    >
      <form id={id} className="task-form" onSubmit={submit} onChange={forgetRefusal}>
        <label className="task-field">
          <span>Title</span>
          <input
            autoFocus
            value={title}
            maxLength={TITLE_MAX}
            readOnly={pending}
            aria-describedby={refusal}
            onChange={(event) => setTitle(event.target.value)}
          />
        </label>
        <label className="task-field">
          <span>Brief</span>
          <textarea
            value={brief}
            maxLength={BRIEF_MAX}
            readOnly={pending}
            aria-describedby={refusal}
            rows={6}
            onChange={(event) => setBrief(event.target.value)}
          />
        </label>
        <AssigneeFields {...assignee} none="No one yet" isDisabled={pending} refusal={refusal} />
        <Problem id={`${id}-refusal`} why={refused} />
      </form>
    </Dialog>
  );
}
