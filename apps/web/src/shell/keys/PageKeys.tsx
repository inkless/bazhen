import { isApple } from "@bazhen/web-ui/keys.ts";
import { type RefObject, useEffect, useLayoutEffect, useRef } from "react";
import { isDesktop } from "../../host/host.ts";
import { useBackToTerminal } from "./back-to-terminal.ts";
import { type AppKeyPage, behindModal } from "./listen.ts";
import { currentOver, useOver } from "../router.tsx";
import { step } from "../steps.ts";
import { useAppKey } from "./AppKeys.tsx";
import { answerAsked } from "./frame-keys.ts";
import { listenForPageKeys, listenForSteps, STEP_PRESSES } from "./page-keys.ts";

export interface PageKeysProps {
  /** Brings the page's screen to the front, where a window shows one region at a time. */
  readonly show: () => void;
  /** Given what goes back to the terminal, for the drawer that does it as it closes. */
  readonly backRef: RefObject<() => boolean>;
}

const PAGE: AppKeyPage = {
  window,
  activeElement: () => document.activeElement,
  modalOpen: () => behindModal(document.getElementById("root")),
};

/** The page, whose modals but a picture hold it where it is: that one is closed by a step back. */
const STEPPED: AppKeyPage = {
  ...PAGE,
  modalOpen: () => currentOver() === undefined && PAGE.modalOpen(),
};

/**
 * The keys that step back and forward, and the page's own, outside a terminal. It draws nothing, and is apart from the frame so that a
 * change of the shells doesn't draw the frame again.
 */
export function PageKeys({ show, backRef }: PageKeysProps) {
  const goBack = useBackToTerminal(show);
  const latest = useRef(goBack);
  useLayoutEffect(() => {
    latest.current = goBack;
    backRef.current = goBack;
  });
  const isOver = useOver() !== undefined;
  useAppKey("back", () => step(-1), isOver);
  useAppKey("forward", () => step(1), isOver);
  useEffect(() => listenForPageKeys(PAGE, { back: () => latest.current() }), []);
  useEffect(() => {
    const { userAgent } = navigator;
    if (!isDesktop(userAgent) || isApple(userAgent)) return undefined;
    const stops = [listenForSteps(STEPPED, step), answerAsked(window, () => STEP_PRESSES)];
    return () => {
      for (const stop of stops) stop();
    };
  }, []);
  return null;
}
