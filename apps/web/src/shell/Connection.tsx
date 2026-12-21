import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { type ReactNode, useEffect, useRef } from "react";
import { useConnection } from "../subjects/connection.ts";
import { useToast } from "./toasts.tsx";

/** What the banner says of each way the page can't hear the daemon. */
const SAID: Record<"unreached" | "down" | "unpaired", ReactNode> = {
  unreached: "Can't reach Bazhen.",
  down: "Can't reach Bazhen. Showing what it last said.",
  unpaired: (
    <>
      This browser isn&apos;t paired with Bazhen. Run <code>bazhen devices pair</code> in a terminal
      to pair it.
    </>
  ),
};

/**
 * The app's one banner over what the daemon last said, at the head of the centre: while the page
 * can't reach the daemon, saying it shows what the daemon last said only once it has heard it, or
 * while the daemon refuses this browser. It is read out as it changes, so its
 * live region stays drawn when there is nothing to say.
 */
export function ConnectionBanner() {
  const { link } = useConnection();
  const said = link === "up" || link === "connecting" ? undefined : SAID[link];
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
