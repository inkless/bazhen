import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useEffect, useRef } from "react";
import { useConnection } from "../subjects/connection.ts";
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
 * Says once, in a toast that stays, that the daemon is another build than this page, as after an
 * upgrade, with the reload that mends it.
 */
export function useAnotherBuildToast(reload: () => void): void {
  const { anotherBuild } = useConnection();
  const { show } = useToast();
  const said = useRef(false);
  useEffect(() => {
    if (!anotherBuild || said.current) return;
    said.current = true;
    show("Bazhen was updated.", {
      detail: "Reload to use the new version.",
      action: { label: "Reload", onAction: reload },
    });
  }, [anotherBuild, show, reload]);
}
