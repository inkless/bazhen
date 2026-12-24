import { NewTaskBrief } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { useState } from "react";
import { navigateFromHere } from "../../shell/router.tsx";
import { type TaskAsked, useTaskActions } from "../../subjects/task.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { useTryKey } from "./commands.ts";
import { taskOf } from "./new-task.ts";
import type { TaskAgent } from "./sections.ts";
import { SendDialog, useSendDialog } from "./SendDialog.tsx";

/** Asks for the task, one at a time, and opens its page. A refusal leaves the form as it was. */
function useCreate() {
  const actions = useTaskActions();
  const tries = useTryKey(() => actions.newKey());
  const [isPending, setPending] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const create = (asked: TaskAsked, landed: () => void) => {
    setPending(true);
    setRefused(null);
    const go = navigateFromHere();
    actions
      .create(asked, tries.keyFor(asked))
      .then(
        (id) => {
          tries.landed();
          landed();
          go({ name: "task", id });
        },
        (error: unknown) => {
          tries.failed(error);
          setRefused(failureOf(error));
        },
      )
      .finally(() => setPending(false));
  };
  return { create, isPending, refused, forgetRefusal: () => setRefused(null) };
}

/** The button that makes a task, and its dialog. */
export function NewTask({ agents }: { agents: readonly TaskAgent[] | undefined }) {
  const { create, ...asking } = useCreate();
  const { open, key, dialog } = useSendDialog(asking.forgetRefusal);
  return (
    <>
      <Button icon="plus" onPress={open}>
        New task
      </Button>
      <SendDialog
        key={key}
        title="New task"
        asks="What should be done?"
        hint="The first line is its title."
        maxLength={NewTaskBrief.maxLength ?? undefined}
        agents={agents}
        onSend={(words, assign, landed) => create({ ...taskOf(words), assign }, landed)}
        {...asking}
        {...dialog}
      />
    </>
  );
}
