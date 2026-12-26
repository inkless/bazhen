import { type ReactElement, type ReactNode, useState } from "react";
import { Button } from "./Button.tsx";
import { Dialog, type Opening } from "./Dialog.tsx";

/** How it opens: from a button, or from the screen, as from a menu's item, which is gone by then. */
type Asking =
  | {
      /**
       * The button's label, or a `Button` of its own, as one that is `primary` or can be busy. Its
       * own `isDisabled` then says whether it opens.
       */
      trigger: string | ReactElement;
      isOpen?: never;
      onOpenChange?: never;
      /** Each time it opens, as for a body that starts afresh rather than as it was left. */
      onOpen?: () => void;
    }
  | {
      trigger?: never;
      isOpen: boolean;
      onOpenChange: (isOpen: boolean) => void;
      onOpen?: never;
    };

export type ConfirmDialogProps = Asking & {
  title: ReactNode;
  /** What the confirm does, in words, or a body of its own, as a list of what it takes with it. */
  message: ReactNode;
  confirm: string;
  onConfirm: () => void;
  /** Neither opens nor confirms, as while a command is on its way. */
  isDisabled: boolean;
  /** Whether the confirm ends or discards something: then it is drawn in the danger tone. */
  destructive?: boolean;
};

/**
 * Asks before something is done, as an alert dialog. The modal traps focus, gives it back to what
 * had it, and closes on Escape or Cancel; a tap outside leaves it open, as it waits for an answer.
 * Its confirm acts once per opening: it stays on screen while the modal animates out, and a second
 * tap there must not send the command again.
 */
export function ConfirmDialog({
  trigger,
  isOpen,
  onOpenChange,
  title,
  message,
  confirm,
  onConfirm,
  onOpen,
  isDisabled,
  destructive = false,
}: ConfirmDialogProps) {
  const [confirmed, setConfirmed] = useState(false);
  const [wasOpen, setWasOpen] = useState(isOpen);
  if (isOpen !== wasOpen) {
    setWasOpen(isOpen);
    if (isOpen) setConfirmed(false);
  }
  const opening: Opening =
    trigger === undefined
      ? { isOpen, onOpenChange }
      : {
          trigger:
            typeof trigger === "string" ? (
              <Button isDisabled={isDisabled}>{trigger}</Button>
            ) : (
              trigger
            ),
          onOpenChange: (open) => {
            if (!open) return;
            setConfirmed(false);
            onOpen?.();
          },
        };
  return (
    <Dialog
      {...opening}
      role="alertdialog"
      title={title}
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
