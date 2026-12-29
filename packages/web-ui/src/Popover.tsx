import type { ReactElement, ReactNode, RefObject } from "react";
import {
  Dialog,
  DialogTrigger,
  Heading,
  Popover as AriaPopover,
  type PopoverProps as AriaPopoverProps,
} from "react-aria-components";
import { useScrollFocus } from "./scroll-focus.ts";

/** How it opens: from a button it draws, or from the screen, under one that the screen draws. */
type PopoverOpening =
  | {
      /** A Button from this directory, which opens it and gets focus back when it closes. */
      trigger: ReactElement;
      /** Open from the first draw, as a story shows it. */
      defaultOpen?: boolean;
      under?: never;
      isOpen?: never;
      onOpenChange?: never;
    }
  | {
      trigger?: never;
      defaultOpen?: never;
      /** What it stands under. Focus goes back to what had it as it opened. */
      under: RefObject<HTMLElement | null>;
      isOpen: boolean;
      onOpenChange: (isOpen: boolean) => void;
    };

export type PopoverProps = PopoverOpening & {
  /** Its heading, which names it. */
  title: string;
  children: ReactNode;
  placement?: AriaPopoverProps["placement"];
};

/**
 * Content anchored to a button that isn't a list of actions (for those, Menu). Focus moves in and
 * stays inside; Escape or a press outside closes it. Its body is its one scroller.
 */
export function Popover({
  trigger,
  defaultOpen = false,
  under,
  isOpen,
  onOpenChange,
  title,
  children,
  placement = "bottom start",
}: PopoverProps) {
  const body = useScrollFocus();
  const popover = (
    <AriaPopover
      placement={placement}
      offset={4}
      className="popover"
      {...(under === undefined ? {} : { triggerRef: under, isOpen, onOpenChange })}
    >
      <Dialog className="popover-dialog">
        <Heading slot="title" className="popover-title">
          {title}
        </Heading>
        <div className="popover-body" {...body}>
          {children}
        </div>
      </Dialog>
    </AriaPopover>
  );
  if (trigger === undefined) return popover;
  return (
    <DialogTrigger defaultOpen={defaultOpen}>
      {trigger}
      {popover}
    </DialogTrigger>
  );
}
