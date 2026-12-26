import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useMemo } from "react";
import { NoDetails } from "../../shell/frame.ts";
import { FleetWay, PageMessage, WayOut } from "../../shell/PageMessage.tsx";
import { useShell } from "../../subjects/shells.ts";
import { useClock } from "../live.ts";
import { useLeaveClosed } from "./leave.ts";
import { useNewShell } from "./new-shell.ts";
import { NewShellButton } from "./NewShellButton.tsx";
import { type OfferedShell, useOffers } from "./offers.ts";
import { ShellScreen } from "./ShellScreen.tsx";

/** How often a wait moves on while the shell opens or closes, and how often the clock does else. */
const WAIT_TICK_MS = 1_000;
const TICK_MS = 30_000;

const NONE: readonly OfferedShell[] = [];

type ShellPageProps = {
  id: string;
  /** Pins the clock its waits are counted to. */
  now?: number;
};

/** The shell `id` names, live, with its terminal: each shell's page is its own, its actions too. */
export const ShellPage = (props: ShellPageProps) => <OnePage key={props.id} {...props} />;

/** Shown at the address of a shell that is closed, or that never was. */
function ClosedShell() {
  const { place, opening, open } = useNewShell();
  return (
    <PageMessage title="This shell is closed.">
      <NewShellButton place={place} opening={opening} onPress={open} tooltipSide="bottom" />
      <FleetWay />
    </PageMessage>
  );
}

function OnePage({ id, now }: ShellPageProps) {
  const live = useShell(id);
  const shell = live.status === "loading" ? undefined : live.data;
  const isLeaving = useLeaveClosed(id, shell);
  const waiting = shell?.state === "creating" || shell?.state === "closing";
  const clock = useClock(waiting ? WAIT_TICK_MS : TICK_MS, now);
  const offered = useMemo(() => (shell ? [shell] : NONE), [shell]);
  const { pending, closedAt, onOffer } = useOffers(offered);
  if (live.status === "loading") return <Skeleton label="Loading the shell" />;
  const failed = live.status === "error" ? live.error : undefined;
  if (failed?.code === "invalid_request") {
    return (
      <PageMessage title="No shell has this address.">
        <WayOut />
      </PageMessage>
    );
  }
  const error = failed && <ErrorState message={failed.message} />;
  if (live.data === undefined) {
    return (
      <>
        <NoDetails />
        {error}
      </>
    );
  }
  if (live.data === null) return isLeaving ? null : <ClosedShell />;
  return (
    <>
      {error}
      <ShellScreen
        shell={live.data}
        now={clock}
        closedAt={closedAt.get(id)}
        pending={pending.has(id)}
        onOffer={onOffer}
      />
    </>
  );
}
