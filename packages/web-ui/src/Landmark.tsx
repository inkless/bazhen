import { type HTMLAttributes, type ReactNode, type RefObject, useRef } from "react";
import { type AriaLandmarkRole, mergeProps, useLandmark } from "react-aria";

/** The element a landmark is drawn as: the one whose own role is the landmark's, where there is. */
export type LandmarkElement = "header" | "nav" | "main" | "aside" | "section";

export interface LandmarkProps extends Omit<HTMLAttributes<HTMLElement>, "role"> {
  readonly as: LandmarkElement;
  readonly role: AriaLandmarkRole;
  /** Its name, as a screen reader reads it and F6 tells landmarks of one role apart by. */
  readonly label?: string;
  /** The element, for a caller that moves focus to it; the landmark keeps its own otherwise. */
  readonly ref?: RefObject<HTMLElement | null>;
  /** Where F6 puts focus when nothing in the region held it before; the region itself if unset. */
  readonly focus?: () => void;
  readonly children?: ReactNode;
}

/**
 * A region of the page F6 and Shift+F6 move between, in the order the page draws them, as React
 * Aria's landmark manager does it: focus lands on the region's last focused element, or else where
 * `focus` puts it, or the region.
 */
export function Landmark({ as, role, label, ref, focus, children, ...props }: LandmarkProps) {
  const own = useRef<HTMLElement>(null);
  const element = ref ?? own;
  const named = label === undefined ? {} : { "aria-label": label };
  const focused = focus === undefined ? {} : { focus };
  const { landmarkProps } = useLandmark({ role, ...named, ...focused }, element);
  const Element = as;
  return (
    <Element {...mergeProps(props, landmarkProps)} ref={element}>
      {children}
    </Element>
  );
}
