import { createContext, use, useLayoutEffect } from "react";

/** What a screen can ask of the frame it is drawn in. */
export interface FrameWays {
  /** Takes Details, and all that opens it, off the frame until the returned undo. */
  readonly dropDetails: () => () => void;
  /** Goes back to the screen from its Details, in a window that draws one of them alone. */
  readonly leaveDetails: () => void;
  /** Shows the Fleet tab; null where the window has no tabs. */
  readonly showFleet: (() => void) | null;
}

/** A reload of config.toml that was asked for outside Settings, for its part there to do and show. */
export interface ConfigAsk {
  readonly isAsked: boolean;
  readonly take: () => void;
}

/** Null outside the frame, as in a story. */
export const ConfigAskContext = createContext<ConfigAsk | null>(null);

export const FrameContext = createContext<FrameWays | null>(null);

/** Drawn by a screen that has nothing for Details to show, for as long as that is so. */
export function NoDetails() {
  const drop = use(FrameContext)?.dropDetails;
  useLayoutEffect(() => drop?.(), [drop]);
  return null;
}

/** Drawn in Details once what they were of has gone, as the screen says why. */
export function LeaveDetails() {
  const leave = use(FrameContext)?.leaveDetails;
  useLayoutEffect(() => leave?.(), [leave]);
  return null;
}

/** Shows the Fleet tab, where there is one. */
export const useShowFleet = () => use(FrameContext)?.showFleet ?? null;
