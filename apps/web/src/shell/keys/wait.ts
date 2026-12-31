import { type FocusEvent, useRef } from "react";

/** How long what has just come up takes no answer nobody can have meant for it: as long as a double click may take. */
export const SETTLE_MS = 500;

/**
 * The wait before a key that answers counts: one pressed twice could else answer something the person
 * hasn't read, if the first press closed what was there before. It begins as focus arrives at another
 * part than it was in, whatever took it there, and as focus comes to the page. So each thing on a page
 * that can be answered is a part of its own.
 *
 * It begins anew with each key it holds, of which `onEarly` is told. Other keys go on working, and end
 * it no sooner.
 */
export function useWait(onEarly?: () => void) {
  const since = useRef(-Infinity);
  const at = useRef<Element>(null);
  const begin = () => {
    since.current = performance.now();
  };
  return {
    begin,
    /** Goes on the outermost part, for focus that arrives anywhere in it. */
    arrive: ({ target, currentTarget, relatedTarget }: FocusEvent) => {
      const part = target.closest("[data-part]");
      const isFromElsewhere =
        relatedTarget instanceof Node && !currentTarget.contains(relatedTarget);
      if (part !== at.current || isFromElsewhere) begin();
      at.current = part;
    },
    /** Whether the key of `event` comes too early to be taken. */
    holds: ({ timeStamp }: { timeStamp: number }) => {
      if (timeStamp - since.current >= SETTLE_MS) return false;
      // The key may have been pressed before what it meets came up, on a page that was busy.
      since.current = Math.max(since.current, timeStamp);
      onEarly?.();
      return true;
    },
  };
}

export type Wait = ReturnType<typeof useWait>;
