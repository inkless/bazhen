import type { FrameWays } from "./frame.ts";

/** A frame that counts how often what is drawn in it took its Details off. */
export function framed() {
  let dropped = 0;
  const ways: FrameWays = {
    dropDetails: () => {
      dropped += 1;
      return () => undefined;
    },
    leaveDetails: () => undefined,
    showFleet: null,
  };
  return { ways, dropped: () => dropped };
}
