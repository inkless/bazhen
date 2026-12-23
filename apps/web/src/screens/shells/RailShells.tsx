import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useState } from "react";
import { navigateFromHere } from "../../shell/router.tsx";
import { useToast } from "../../shell/toasts.tsx";
import { SHELLS_SHOWN, useShellActions, useShells } from "../../subjects/shells.ts";
import { useLastRoom } from "../../terminal/last-room.ts";
import { useClock, useShown } from "../live.ts";
import { failureOf } from "../needs-you/NeedRowView.tsx";
import { type OfferedShell, useOffers } from "./offers.ts";
import { ShellList } from "./ShellList.tsx";

/** The most the view shows. */
const MOST_SHOWN = 200;

/** How often ages move on, and how often a shell's wait does while one is opening or closing. */
const TICK_MS = 30_000;
const WAIT_TICK_MS = 1_000;

const NONE: readonly OfferedShell[] = [];

/** The rail's shells, live. `now` pins the clock its ages are counted to. */
export function RailShells({ now }: { now?: number }) {
  const [asked, setAsked] = useState(SHELLS_SHOWN);
  const live = useShells(asked);
  const shown = useShown(live);
  const waiting = shown?.shells.some((s) => s.state === "creating" || s.state === "closing");
  const clock = useClock(waiting === true ? WAIT_TICK_MS : TICK_MS, now);
  const { pending, closedAt, onOffer } = useOffers(shown?.shells ?? NONE);
  const actions = useShellActions();
  const lastRoom = useLastRoom();
  const toast = useToast();
  const [opening, setOpening] = useState(false);
  const open = () => {
    setOpening(true);
    const go = navigateFromHere();
    actions
      .open(actions.newKey(), { ...lastRoom() })
      .then(
        (id) => go({ name: "shell", id }),
        (error: unknown) =>
          toast.show("No new shell was opened.", { detail: failureOf(error), failure: true }),
      )
      .finally(() => setOpening(false));
  };
  return (
    <>
      {live.status === "error" && <ErrorState message={live.error.message} />}
      {shown === undefined ? (
        live.status === "loading" && <Skeleton label="Loading the shells" />
      ) : (
        <ShellList
          {...shown}
          now={clock}
          opening={opening}
          pending={pending}
          closedAt={closedAt}
          onOffer={onOffer}
          onNew={open}
          onShowMore={asked < MOST_SHOWN ? () => setAsked(MOST_SHOWN) : undefined}
        />
      )}
    </>
  );
}
