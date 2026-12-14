import type { ReactElement, ReactNode } from "react";
import {
  Dialog,
  DialogTrigger,
  Heading,
  Popover as AriaPopover,
  type PopoverProps as AriaPopoverProps,
} from "react-aria-components";

export type PopoverProps = {
  /** A Button from this directory, which opens it and gets focus back when it closes. */
  trigger: ReactElement;
  /** Its heading, which names it. */
  title: string;
  children: ReactNode;
  placement?: AriaPopoverProps["placement"];
  /** Open from the first draw, as a story shows it. */
  defaultOpen?: boolean;
};

/**
 * Content anchored to a button that isn't a list of actions (for those, Menu). Focus moves in and
 * stays inside; Escape or a press outside closes it.
 */
export function Popover({
  trigger,
  title,
  children,
  placement = "bottom start",
  defaultOpen = false,
}: PopoverProps) {
  return (
    <DialogTrigger defaultOpen={defaultOpen}>
      {trigger}
      <AriaPopover placement={placement} offset={4} className="popover">
        <Dialog className="popover-dialog">
          <Heading slot="title" className="popover-title">
            {title}
          </Heading>
          {children}
        </Dialog>
      </AriaPopover>
    </DialogTrigger>
  );
}
