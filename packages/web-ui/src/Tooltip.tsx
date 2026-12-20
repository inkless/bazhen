import type { ReactNode } from "react";
import {
  Tooltip as AriaTooltip,
  TooltipTrigger,
  type TooltipProps as AriaTooltipProps,
} from "react-aria-components";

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
 * tooltip would only repeat it, and the hint's description replaces the tooltip's.
 */
export function Tooltip({ text, children, placement = "top", defaultOpen = false }: TooltipProps) {
  return (
    <TooltipTrigger defaultOpen={defaultOpen}>
      {children}
      <AriaTooltip placement={placement} offset={6} className="tooltip">
        {text}
      </AriaTooltip>
    </TooltipTrigger>
  );
}
