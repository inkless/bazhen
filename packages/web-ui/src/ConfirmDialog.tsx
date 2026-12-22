import { useState, type ReactNode } from "react";
import { Button } from "./Button.tsx";
import { Dialog } from "./Dialog.tsx";

/**
 * A button that asks before it acts, as an alert dialog. The modal traps focus, gives it back to
 * the trigger, and closes on Escape or Cancel; a tap outside leaves it open, as it waits for an
 * answer. Its confirm acts once per opening: it stays on screen while the modal animates out, and
 * a second tap there must not send the command again.
 */
export function ConfirmDialog({
  trigger,
  title,
  message,
  confirm,
  onConfirm,
  onOpen,
  isDisabled,
  destructive = false,
}: {
  trigger: string;
  title: string;
  /** What the confirm does, in words, or a body of its own, as a list of what it takes with it. */
  message: ReactNode;
  confirm: string;
  onConfirm: () => void;
  /** Each time it opens, as for a body that starts afresh rather than as it was left. */
  onOpen?: () => void;
  /** Neither opens nor confirms, as while a command is on its way. */
  isDisabled: boolean;
  /** Whether the confirm ends or discards something: then it is drawn in the danger tone. */
  destructive?: boolean;
}) {
  const [confirmed, setConfirmed] = useState(false);
  return (
    <Dialog
      role="alertdialog"
      title={title}
      trigger={<Button isDisabled={isDisabled}>{trigger}</Button>}
      onOpenChange={(open) => {
        if (!open) return;
        setConfirmed(false);
        onOpen?.();
      }}
      actions={
        <>
          <Button slot="close">Cancel</Button>
          <Button
            slot="close"
            variant={destructive ? "danger" : "primary"}
            isDisabled={confirmed || isDisabled}
            onPress={() => {
              setConfirmed(true);
              onConfirm();
            }}
          >
            {confirm}
          </Button>
        </>
      }
    >
      {typeof message === "string" ? <p>{message}</p> : message}
    </Dialog>
  );
}
