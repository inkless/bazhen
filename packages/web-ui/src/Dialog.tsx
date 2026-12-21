import { useEffect, type ReactElement, type ReactNode } from "react";
import {
  Dialog as AriaDialog,
  DialogTrigger,
  Heading,
  Modal,
  ModalOverlay,
  Text,
} from "react-aria-components";
import { useScrollFocus } from "./scroll-focus.ts";

/**
 * How an overlay opens: from a trigger, which takes focus back when it closes, or from the screen,
 * as from a key or Go to, with no button to press.
 */
export type Opening =
  | {
      trigger: ReactElement;
      isOpen?: never;
      /** Each time it opens or closes. */
      onOpenChange?: (isOpen: boolean) => void;
    }
  | { trigger?: never; isOpen: boolean; onOpenChange: (isOpen: boolean) => void };

export type DialogProps = Opening & {
  title: string;
  children: ReactNode;
  /** The row of buttons under the body. A button with `slot="close"` closes it as it acts. */
  actions?: ReactNode;
  /** `alertdialog` for one that asks before something happens, such as a confirm. */
  role?: "dialog" | "alertdialog";
  /**
   * Whether Escape and a press outside close it. A press outside never closes an `alertdialog`,
   * which waits for an answer.
   */
  isDismissable?: boolean;
};

/**
 * A task that needs the page's focus: a modal that traps focus, named by its heading. Its body
 * scrolls inside it, so a long one on a phone never scrolls the page.
 */
export function Dialog({
  trigger,
  isOpen,
  onOpenChange,
  title,
  children,
  actions,
  role = "dialog",
  isDismissable = true,
}: DialogProps) {
  const body = useScrollFocus();
  const overlay = (
    <ModalOverlay
      isDismissable={isDismissable && role !== "alertdialog"}
      isKeyboardDismissDisabled={!isDismissable}
      className="modal-overlay"
      {...(trigger === undefined ? { isOpen, onOpenChange } : {})}
    >
      <KeepFocus />
      <Modal className="modal">
        <AriaDialog role={role} className="dialog">
          <Heading slot="title" className="dialog-title">
            {title}
          </Heading>
          {/* An alertdialog is described by its body, so a reader hears what it asks about. */}
          <Text slot="description" elementType="div" className="dialog-body" {...body}>
            {children}
          </Text>
          {actions !== undefined && <div className="dialog-actions">{actions}</div>}
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
  if (trigger === undefined) return overlay;
  return (
    <DialogTrigger {...(onOpenChange === undefined ? {} : { onOpenChange })}>
      {trigger}
      {overlay}
    </DialogTrigger>
  );
}

/**
 * While a modal is open, a press where nothing can take focus leaves focus in it: on the overlay
 * beside it, or on the bare page, where a press lands in the frame before the overlay is hit, and
 * where one on the page under it, which can't be hit, falls through to. Else focus falls to the
 * page a moment, and an Escape then goes nowhere. It is the mousedown whose default moves focus, a
 * tap's included, so that is the one stopped; pointer and touch events, which scroll and which
 * dismiss, are left alone. What React Aria leaves usable above the modal, such as a popover opened
 * from it or the toasts, is none of these, so a press there focuses as it should.
 */
export function KeepFocus() {
  useEffect(() => {
    const keep = (event: MouseEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      const dead =
        target === document.body ||
        target === document.documentElement ||
        target.classList.contains("modal-overlay");
      if (dead) event.preventDefault();
    };
    document.addEventListener("mousedown", keep, { capture: true });
    return () => {
      document.removeEventListener("mousedown", keep, { capture: true });
    };
  }, []);
  return null;
}
