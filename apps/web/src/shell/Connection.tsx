import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useEffect, useRef } from "react";
import { ANOTHER_BUILD_STEPS, useConnection } from "../subjects/connection.ts";
import { useToast } from "./toasts.tsx";

/** What the banner says of each way the page can't hear the daemon. */
const SAID = {
  unreached: "Can't reach Bazhen.",
  down: "Can't reach Bazhen. Showing what it last said.",
};

/**
 * The app's one banner over what the daemon last said, at the head of the centre: while the page
 * can't reach the daemon, saying it shows what the daemon last said only once it has heard it. It is
 * read out as it changes, so its live region stays drawn when there is nothing to say. A browser
 * the daemon refuses gets the pairing form in the shell's place (`app.tsx`).
 */
export function ConnectionBanner() {
  const { link } = useConnection();
  const said = link === "unreached" || link === "down" ? SAID[link] : undefined;
  return (
    <div role="status" className="bz-shell-banner-slot">
      {said !== undefined && (
        <p className="bz-shell-banner">
          <Icon name="circle-alert" size="sm" />
          {said}
        </p>
      )}
    </div>
  );
}

/**
 * Says in a toast, while the daemon is another build than this page, what to do about it, with the
 * reload. One the person closes stays closed until the builds match and differ again.
 */
export function useAnotherBuildToast(reload: () => void): void {
  const { anotherBuild } = useConnection();
  const { show, close } = useToast();
  const latest = useRef(reload);
  useEffect(() => {
    latest.current = reload;
  }, [reload]);
  useEffect(() => {
    if (!anotherBuild) return undefined;
    const key = show("This page and Bazhen are different builds.", {
      detail: ANOTHER_BUILD_STEPS,
      action: { label: "Reload", onAction: () => latest.current() },
    });
    return () => close(key);
  }, [anotherBuild, show, close]);
}
