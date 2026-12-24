import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import { useBackToTerminal } from "./back-to-terminal.ts";
import { behindModal } from "./listen.ts";
import { listenForPageKeys } from "./page-keys.ts";

export interface PageKeysProps {
  /** Brings the page's screen to the front, where a window shows one region at a time. */
  readonly show: () => void;
  /** Given what goes back to the terminal, for the drawer that does it as it closes. */
  readonly backRef: RefObject<() => boolean>;
}

/**
 * The page's own keys, outside a terminal. It draws nothing, and is apart from the frame so that a
 * change of the shells doesn't draw the frame again.
 */
export function PageKeys({ show, backRef }: PageKeysProps) {
  const goBack = useBackToTerminal(show);
  const latest = useRef(goBack);
  useLayoutEffect(() => {
    latest.current = goBack;
    backRef.current = goBack;
  });
  useEffect(
    () =>
      listenForPageKeys(
        {
          window,
          activeElement: () => document.activeElement,
          modalOpen: () => behindModal(document.getElementById("root")),
        },
        { back: () => latest.current() },
      ),
    [],
  );
  return null;
}
