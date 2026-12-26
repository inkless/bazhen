import { Button } from "@bazhen/web-ui/Button.tsx";
import { Dialog } from "@bazhen/web-ui/Dialog.tsx";
import { type SubmitEvent, useEffect, useId, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { navigateFromHere } from "../../shell/router.tsx";
import { mayBeDone, useStartPreview } from "../../subjects/launch.ts";
import { refusalOf } from "../../subjects/refusal.ts";
import { useShellActions } from "../../subjects/shells.ts";
import { useLastRoom } from "../../terminal/last-room.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { useKeyOf } from "../request-key.ts";
import { FolderField, Problem } from "../start-agent/fields.tsx";

type OtherFolderProps = {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
};

/** Asks for the folder to open a shell in, and goes to it. Each opening starts empty. */
export function OtherFolder(props: OtherFolderProps) {
  const { isOpen } = props;
  const [opening, setOpening] = useState({ isOpen, count: 0 });
  if (opening.isOpen !== isOpen) {
    setOpening({ isOpen, count: opening.count + (isOpen ? 1 : 0) });
  }
  return <OtherFolderForm key={opening.count} {...props} />;
}

function OtherFolderForm({ isOpen, onOpenChange }: OtherFolderProps) {
  const id = useId();
  const actions = useShellActions();
  const lastRoom = useLastRoom();
  const keys = useKeyOf(() => actions.newKey());
  const [folder, setFolder] = useState("");
  /** Whether the person is done typing for now, so what is wrong with the folder can be said. */
  const [left, setLeft] = useState(false);
  const [pending, setPending] = useState(false);
  const [refused, setRefused] = useState<{ why: string; isOfFolder: boolean } | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const cwd = folder.trim();
  const { refusal } = useStartPreview(isOpen ? cwd : "", undefined);
  const checked = left && refusal !== null ? failureOf(refusal) : null;
  const why = refused?.isOfFolder ? refused.why : checked;
  useEffect(() => {
    if (refused?.isOfFolder) input.current?.focus();
  }, [refused]);

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (cwd === "" || pending) return;
    setPending(true);
    setRefused(null);
    const go = navigateFromHere();
    const asked = { cwd, ...lastRoom() };
    actions.open(keys.keyOf(asked), asked).then(
      (shell) => {
        flushSync(() => onOpenChange(false));
        go({ name: "shell", id: shell });
      },
      (error: unknown) => {
        if (!mayBeDone(error)) keys.settle();
        const isOfFolder = refusalOf(error).code === "invalid_request";
        setRefused({ why: failureOf(error), isOfFolder });
        setPending(false);
      },
    );
  };
  return (
    <Dialog
      title="Open a shell in a folder"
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
          form={`${id}-form`}
          variant="primary"
          isPending={pending}
          isDisabled={cwd === ""}
        >
          Open shell
        </Button>
      }
    >
      <form id={`${id}-form`} className="start-agent" onSubmit={submit}>
        <FolderField
          id={`${id}-folder`}
          label="Folder"
          ref={input}
          value={folder}
          why={why}
          isDisabled={pending}
          autoFocus
          onType={(typed) => {
            setFolder(typed);
            setLeft(false);
            setRefused(null);
          }}
          onLeave={() => setLeft(true)}
          onPick={(picked) => {
            setFolder(picked);
            setLeft(true);
            setRefused(null);
          }}
        />
        <Problem id={`${id}-open`} why={refused?.isOfFolder === false ? refused.why : null} />
      </form>
    </Dialog>
  );
}
