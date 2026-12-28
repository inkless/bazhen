import type { ReactElement, ReactNode } from "react";
import {
  Dialog as AriaDialog,
  DialogTrigger,
  Heading,
  Modal,
  ModalOverlay,
  Text,
} from "react-aria-components";
import { useKeepFocus } from "./keep-focus.ts";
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
  title: ReactNode;
  children: ReactNode;
  /** A button beside the title, such as a form's Cancel; it stays in view as the body scrolls. */
  headAction?: ReactNode;
  /** The row of buttons under the body. A button with `slot="close"` closes it as it acts. */
  actions?: ReactNode;
  /** `wide` for a form whose rows need the room; either fills a narrower screen. */
  width?: "regular" | "wide";
  /** Keeps one height as what it holds comes and goes, for a form whose fields change with its answers. */
  keepsHeight?: boolean;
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
  headAction,
  actions,
  width = "regular",
  keepsHeight = false,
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
      <Modal
        className={`modal${width === "wide" ? " modal-wide" : ""}${keepsHeight ? " modal-keeps-height" : ""}`}
      >
        <AriaDialog role={role} className="dialog">
          <div className="dialog-head">
            <Heading slot="title" className="dialog-title">
              {title}
            </Heading>
            {headAction}
          </div>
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

/** Keeps focus in the modal it is drawn in, by `useKeepFocus`. */
function KeepFocus() {
  useKeepFocus();
  return null;
}
