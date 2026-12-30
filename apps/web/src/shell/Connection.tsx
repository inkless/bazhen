import { Button, IconButton } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { useCallback, useEffect, useRef, useState } from "react";
import { ANOTHER_BUILD_STEPS, useConnection } from "../subjects/connection.ts";
import { useCarryWords } from "../subjects/needs-you.ts";
import { useQuietReturn } from "../terminal/quiet-return.ts";
import { useUpdates } from "../subjects/updates.ts";
import { NewVersionLine } from "./NewVersion.tsx";
import { OlderAppLine } from "./OlderApp.tsx";
import { useToast } from "./toasts.tsx";

/** What the banner says of each way the page can't hear the daemon. */
const SAID = {
  unreached: "Can't reach Bazhen.",
  down: "Can't reach Bazhen. Showing what it last said.",
};

/** That the daemon serves another page than this one, and what the person can do about it. */
export interface Renewal {
  readonly isDue: boolean;
  readonly reload: () => void;
  /** Says no more of it until the daemon serves yet another page. */
  readonly close: () => void;
}

/**
 * Whether to say that Bazhen was updated since this page was loaded, which `reload` mends. While
 * `isHeld` it waits, as when a reload would lose what the person has left aside.
 */
export function useRenewal(reload: () => void, isHeld: boolean): Renewal {
  const { newPage } = useConnection();
  const [closed, setClosed] = useState<string | null>(null);
  return {
    isDue: newPage !== null && newPage !== closed && !isHeld,
    reload,
    close: () => setClosed(newPage),
  };
}

/**
 * `load`, once what is half written in Needs you goes over to the next page. Where it can't, a toast
 * says so and leaves the choice to the person.
 */
export function useReload(load: () => void): () => void {
  const carry = useCarryWords();
  const { show } = useToast();
  return useCallback(() => {
    if (carry()) {
      load();
      return;
    }
    show("A reload would lose what you wrote in Needs you.", {
      failure: true,
      detail: "This browser can't keep it. Send it first, or reload without it.",
      action: { label: "Reload anyway", onAction: load },
    });
  }, [carry, load, show]);
}

/**
 * The app's one banner, at the head of the centre. Over what the daemon last said, while the page
 * can't reach the daemon, it says so, and that it shows what the daemon last said only once it has
 * heard it. Once the daemon serves a newer page than this one, it says that Bazhen was updated, with
 * the reload; where the daemon speaks another protocol too, it refuses this page's terminals, so the
 * banner says that they have stopped and can't be closed. The first stays until the daemon has said
 * what it serves, so that the second takes its place and a terminal under them changes its size once.
 * With neither to say, it says that a newer version of Bazhen is here, until the person closes that,
 * and then, in the desktop app, that there is a newer version of the app. It is read out as it
 * changes, so its live region stays drawn when there is nothing to say. A browser the daemon refuses
 * gets the pairing form in the shell's place (`app.tsx`). In the moment after the page is shown again
 * it says nothing of a lost connection, as one lost meanwhile is being replaced.
 */
export function ConnectionBanner({ renewal }: { renewal: Renewal }) {
  const { link, checking, anotherBuild } = useConnection();
  const updates = useUpdates();
  const { newer, this: runs } =
    updates.status === "ready" ? updates.data : { newer: null, this: null };
  const isNewer = newer !== null && !newer.closed;
  const away = link === "unreached" || link === "down" ? link : null;
  const isQuiet = useQuietReturn(away !== null);
  // Only what was said stays until the check is done: after a quiet return it would come up late.
  const [stays, setStays] = useState(false);
  const isSaid = away === null ? checking !== null && stays : !isQuiet;
  if (isSaid !== stays) setStays(isSaid);
  const cut = isSaid ? (away ?? checking) : null;
  return (
    <div role="status" className="bz-shell-banner-slot">
      {cut !== null && (
        <p className="bz-shell-banner">
          <Icon name="circle-alert" size="sm" />
          {SAID[cut]}
        </p>
      )}
      {cut === null && renewal.isDue && (
        <div className="bz-shell-banner bz-shell-banner-due">
          <Icon name="info" size="sm" />
          <span className="bz-shell-banner-said">
            {anotherBuild ? (
              <>
                <span className="bz-shell-banner-more">Bazhen was updated. </span>
                Terminals here have stopped
                <span className="bz-shell-banner-more"> until you reload</span>.
              </>
            ) : (
              <>
                Bazhen was updated.
                <span className="bz-shell-banner-more"> Reload to use the new version.</span>
              </>
            )}
          </span>
          {/* A press leaves the cursor in the terminal it is in. */}
          <Button size="sm" preventFocusOnPress onPress={renewal.reload}>
            Reload
          </Button>
          {!anotherBuild && (
            <IconButton
              size="sm"
              icon="x"
              aria-label="Close"
              preventFocusOnPress
              onPress={renewal.close}
            />
          )}
        </div>
      )}
      {cut === null && !renewal.isDue && isNewer && <NewVersionLine update={newer} />}
      {cut === null && !renewal.isDue && !isNewer && runs !== null && <OlderAppLine runs={runs} />}
    </div>
  );
}

/**
 * Says in a toast, while the daemon speaks another protocol than this page and serves no newer page,
 * what to do about it, with the reload. One the person closes stays closed until the builds match
 * and differ again.
 */
export function useAnotherBuildToast(reload: () => void): void {
  const { anotherBuild, newPage } = useConnection();
  const isSaid = anotherBuild && newPage === null;
  const { show, close } = useToast();
  const latest = useRef(reload);
  useEffect(() => {
    latest.current = reload;
  }, [reload]);
  useEffect(() => {
    if (!isSaid) return undefined;
    const key = show("This page and Bazhen are different builds.", {
      detail: ANOTHER_BUILD_STEPS,
      action: { label: "Reload", onAction: () => latest.current() },
    });
    return () => close(key);
  }, [isSaid, show, close]);
}
