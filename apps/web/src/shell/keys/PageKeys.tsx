import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useAppKeyHandlers } from "./AppKeys.tsx";
import { useBackToTerminal } from "./back-to-terminal.ts";
import { behindModal } from "./listen.ts";
import { listenForPageKeys } from "./page-keys.ts";
import "./page-keys.css";

export interface PageKeysProps {
  /** Brings the page's screen to the front, where a window shows one region at a time. */
  readonly show: () => void;
  /** Given what goes back to the terminal, for the drawer that does it as it closes. */
  readonly backRef: RefObject<() => boolean>;
}

/**
 * The page's own keys, outside a terminal, and what G waits for while it does. It is apart from
 * the frame, so a change of the shells or of that wait doesn't draw the frame again.
 */
export function PageKeys({ show, backRef }: PageKeysProps) {
  const handlers = useAppKeyHandlers();
  const [waiting, setWaiting] = useState(false);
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
        {
          go: (action) => handlers?.handler(action)?.(),
          back: () => latest.current(),
          waits: setWaiting,
        },
      ),
    [handlers],
  );
  // Drawn while it is empty too, so what fills it is read out.
  return (
    <p role="status" className="page-keys">
      {waiting && (
        <span className="page-keys-line">
          <b>g</b> then <b>n</b> Needs you · <b>t</b> Tasks
        </span>
      )}
    </p>
  );
}
