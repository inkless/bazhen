import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useMemo } from "react";
import { NoDetails } from "../../shell/frame.ts";
import { FleetWay, PageMessage, WayOut } from "../../shell/PageMessage.tsx";
import { useShell } from "../../subjects/shells.ts";
import { terminalInput, inTerminal } from "../../terminal/focus.ts";
import { useClock } from "../live.ts";
import { useShellAttempts, useShellClose } from "./close.ts";
import { useShellClosing } from "./closing.tsx";
import { useLeaveClosed } from "./leave.ts";
import { useNewShell } from "./new-shell.ts";
import { NewShellButton } from "./NewShellButton.tsx";
import { type OfferedShell, useOffers } from "./offers.ts";
import type { ClosableShell } from "./shell-close.ts";
import { ShellScreen } from "./ShellScreen.tsx";

/** How often a wait moves on while the shell opens or closes, and how often the clock does else. */
const WAIT_TICK_MS = 1_000;
const TICK_MS = 30_000;

const NONE: readonly (OfferedShell & ClosableShell)[] = [];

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
  const onClose = useShellClose(useShellAttempts());
  const { ask } = useShellClosing({
    shells: offered,
    shown: offered[0],
    label: shell?.label ?? "",
    now: clock,
    closedAt,
    onOffer,
    onClose,
    // `useLeaveClosed` takes them on once it has closed.
    onLeave: () => undefined,
    onPick: () => undefined,
    land: () => terminalInput(document)?.focus(),
    focused: () => inTerminal(document.activeElement),
  });
  if (live.status === "loading") return <Skeleton label="Loading the shell" />;
  const failed = live.status === "error" ? live.error : undefined;
  if (failed?.code === "invalid_request") {
    return (
      <PageMessage title="No shell has this address.">
        <WayOut />
      </PageMessage>
    );
  }
  const error = failed && <ErrorState message={`Couldn't read the shell: ${failed.message}`} />;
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
      >
        {ask}
      </ShellScreen>
    </>
  );
}
