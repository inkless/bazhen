import { type ReactNode, useEffect, useState } from "react";
import {
  Tooltip as AriaTooltip,
  TooltipTrigger,
  type TooltipProps as AriaTooltipProps,
} from "react-aria-components";
import { flushSync } from "react-dom";

export type TooltipProps = {
  /** What the control does. It repeats the control's own name, which it never replaces. */
  text: string;
  /** One focusable control from this directory, such as a Button. */
  children: ReactNode;
  placement?: AriaTooltipProps["placement"];
  /** Open from the first draw, as a story shows it. */
  defaultOpen?: boolean;
};

/**
 * A control's name, shown on pointer hover and on keyboard focus, after React Aria's delay. It is
 * never the only name: a screen reader reads the control's own, and touch has no hover. A Button
 * that draws a key hint in one reports it, and is still drawn: its label is on screen, so the
 * tooltip would only repeat it, and the hint's description replaces the tooltip's. Escape closes it
 * and goes on to what it was pressed in, a terminal say.
 */
export function Tooltip({ text, children, placement = "top", defaultOpen = false }: TooltipProps) {
  const [isOpen, setOpen] = useState(defaultOpen);
  useEffect(() => {
    if (!isOpen) return undefined;
    // React Aria stops an open tooltip's Escape at the document, so it is closed before that.
    const close = ({ key }: KeyboardEvent) => {
      if (key === "Escape") flushSync(() => setOpen(false));
    };
    window.addEventListener("keydown", close, true);
    return () => window.removeEventListener("keydown", close, true);
  }, [isOpen]);
  return (
    <TooltipTrigger isOpen={isOpen} onOpenChange={setOpen}>
      {children}
      <AriaTooltip placement={placement} offset={6} className="tooltip">
        {text}
      </AriaTooltip>
    </TooltipTrigger>
  );
}
