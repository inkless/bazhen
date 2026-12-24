import type { Grant } from "@bazhen/protocol/web";
import { Button } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { type SubmitEvent, useId, useState } from "react";
import type { TaskAgent } from "./sections.ts";
import { Problem, SendTo, useSendTo } from "./SendTo.tsx";

export type SendForm = {
  title: string;
  /** What its one box asks for. */
  asks: string;
  /** Said under the box. */
  hint?: string;
  maxLength?: number | undefined;
  /** It may be sent with nothing in the box. */
  isOptional?: boolean;
  /** Whom it goes to unless another is picked, by id. */
  first?: string | undefined;
  /** The fleet's agents; left out while they can't be read. */
  agents: readonly TaskAgent[] | undefined;
  /** What was sent is under way. */
  isPending: boolean;
  /** Why the last send was refused, which leaves the form as it was. */
  refused: string | null;
  forgetRefusal: () => void;
  /** `landed` closes the form. */
  onSend: (words: string, to: Grant, landed: () => void) => void;
};

export type SendDialogProps = SendForm & {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
};

/** Whether the form is open, and the props of its dialog: each opening starts from an empty one. */
export function useSendDialog(forgetRefusal: () => void) {
  const [{ isOpen, count }, setOpening] = useState({ isOpen: false, count: 0 });
  return {
    open: () => {
      forgetRefusal();
      setOpening({ isOpen: true, count: count + 1 });
    },
    key: count,
    dialog: { isOpen, onOpenChange: (open: boolean) => setOpening({ isOpen: open, count }) },
  };
}

/** Says something to an agent about a task, new or not: one box, and whom it goes to. */
export function SendDialog({
  title,
  asks,
  hint,
  maxLength,
  isOptional = false,
  first,
  agents,
  isPending,
  refused,
  forgetRefusal,
  onSend,
  isOpen,
  onOpenChange,
}: SendDialogProps) {
  const id = useId();
  const [words, setWords] = useState("");
  const sendTo = useSendTo(agents, first);
  const { grant } = sendTo;
  const refusal = refused === null ? undefined : `${id}-refusal`;
  const canSend = grant !== null && (isOptional || words.trim() !== "");
  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (canSend && !isPending) onSend(words, grant, () => onOpenChange(false));
  };
  return (
    <Dialog
      title={title}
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
        <Button
          type="submit"
          form={id}
          variant="primary"
          isPending={isPending}
          isDisabled={!canSend}
        >
          Send
        </Button>
      }
    >
      <form id={id} className="task-form" onSubmit={submit} onChange={forgetRefusal}>
        <div className="task-field">
          <label className="task-field">
            <span>{asks}</span>
            <textarea
              autoFocus
              value={words}
              maxLength={maxLength}
              readOnly={isPending}
              aria-describedby={refusal ?? (hint === undefined ? undefined : `${id}-hint`)}
              rows={5}
              onChange={(event) => setWords(event.target.value)}
            />
          </label>
          {hint !== undefined && (
            <p id={`${id}-hint`} className="task-hint">
              {hint}
            </p>
          )}
        </div>
        <SendTo {...sendTo} isDisabled={isPending} refusal={refusal} />
        <Problem id={`${id}-refusal`} why={refused} />
      </form>
    </Dialog>
  );
}
