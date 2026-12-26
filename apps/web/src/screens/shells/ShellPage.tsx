import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useMemo } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { useShell } from "../../subjects/shells.ts";
import { terminalInput, inTerminal } from "../../terminal/focus.ts";
import { useClock } from "../live.ts";
import { useShellAttempts, useShellClose } from "./close.ts";
import { useShellClosing } from "./closing.tsx";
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

function OnePage({ id, now }: ShellPageProps) {
  const live = useShell(id);
  const shell = live.status === "loading" ? undefined : live.data;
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
    // The page stays, and says the shell is closed.
    onLeave: () => undefined,
    onPick: () => undefined,
    land: () => terminalInput(document)?.focus(),
    focused: () => inTerminal(document.activeElement),
  });
  if (live.status === "loading") return <Skeleton label="Loading the shell" />;
  const failed = live.status === "error" ? live.error : undefined;
  if (failed?.code === "invalid_request") {
    return (
      <EmptyState title="No shell has this address.">
        <RouteLink to={{ name: "needs-you" }}>Go to Needs you</RouteLink>
      </EmptyState>
    );
  }
  const error = failed && <ErrorState message={failed.message} />;
  if (live.data === undefined) return error;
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
