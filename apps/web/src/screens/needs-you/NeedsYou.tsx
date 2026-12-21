import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useEffect, useState } from "react";
import { useHost } from "../../host/hooks.ts";
import type { NotifyPermission } from "../../host/host.ts";
import { type NeedsYou, useNeedsYou } from "../../subjects/needs-you.ts";
import { ClosedRowView, NeedRowView } from "./NeedRowView.tsx";
import "./needs-you.css";

/** How many more closed rows each ask shows: the protocol's step for a list's size. */
export const CLOSED_STEP = 20;

/** How often "how long it waited" moves on, which is as fine as it reads. */
const TICK_MS = 30_000;

/** The time, moved on every half minute; `fixed` pins it, for a test or a story. */
function useClock(fixed: number | undefined): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (fixed !== undefined) return undefined;
    const timer = setInterval(() => setNow(Date.now()), TICK_MS);
    return () => clearInterval(timer);
  }, [fixed]);
  return fixed ?? now;
}

/**
 * What needs the person as the subject gives it, or, while a larger view of it loads after
 * "Show closed", what the smaller one showed: asking for closed rows doesn't blank the screen.
 */
function useShown(needs: ReturnType<typeof useNeedsYou>): NeedsYou | undefined {
  const [last, setLast] = useState<NeedsYou | undefined>(undefined);
  if (needs.status === "loading") return last;
  if (needs.data !== undefined && needs.data !== last) setLast(needs.data);
  return needs.data;
}

/** The ask to notify, offered until the browser has been asked; a refusal is said once. */
function NotifyControl() {
  const host = useHost();
  const [permission, setPermission] = useState<NotifyPermission>(() => host.notifyPermission());
  if (permission === "denied") {
    return (
      <p className="need-note">Notifications are blocked in this browser&apos;s site settings.</p>
    );
  }
  if (permission !== "default") return null;
  const ask = () => {
    host.askToNotify().then(setPermission, () => setPermission("unsupported"));
  };
  return (
    <Button variant="quiet" onPress={ask}>
      Notify me in this browser
    </Button>
  );
}

/**
 * The Needs you screen: every open item and notice in the daemon's order, and the latest closed
 * on request. `now` pins the clock its waits are counted from.
 */
export function NeedsYouScreen({ now }: { now?: number }) {
  const [closed, setClosed] = useState(0);
  const needs = useNeedsYou(closed);
  const shown = useShown(needs);
  const clock = useClock(now);

  return (
    <section className="needs-you" aria-labelledby="needs-you-heading">
      <header className="needs-you-head">
        <h1 id="needs-you-heading">Needs you</h1>
        {shown !== undefined && (
          <span className="needs-you-count">
            {shown.open.length}
            <span className="visually-hidden"> open</span>
          </span>
        )}
        <p className="needs-you-scope">All projects, most urgent first</p>
        <NotifyControl />
      </header>
      {/* Focusable, so the keys that scroll a page scroll the list. */}
      <div className="needs-you-scroll" role="region" aria-label="What needs you" tabIndex={0}>
        <div className="needs-you-body">
          {needs.status === "error" && <ErrorState message={needs.error.message} />}
          {shown === undefined ? (
            needs.status === "loading" && <Skeleton label="Loading what needs you" />
          ) : (
            <>
              {shown.open.length === 0 ? (
                <EmptyState title="Nothing needs you." />
              ) : (
                <ul className="needs-list" aria-label="Open">
                  {shown.open.map((row) => (
                    <NeedRowView key={row.id} row={row} now={clock} />
                  ))}
                </ul>
              )}
              <Closed needs={shown} asked={closed} ask={setClosed} />
            </>
          )}
        </div>
      </div>
    </section>
  );
}

/** The closed rows, asked for `CLOSED_STEP` at a time; none until asked. */
function Closed({
  needs,
  asked,
  ask,
}: {
  needs: NeedsYou;
  asked: number;
  ask: (closed: number) => void;
}) {
  if (needs.closedCount === 0) return null;
  const more = asked > 0 && needs.closed.length < needs.closedCount && needs.closed.length >= asked;
  return (
    <>
      {asked > 0 && (
        <ul className="needs-list" aria-label="Closed">
          {needs.closed.map((row) => (
            <ClosedRowView key={row.id} row={row} />
          ))}
        </ul>
      )}
      <div className="needs-you-closed">
        <span>{`${needs.closedCount} closed.`}</span>
        <Button onPress={() => ask(asked === 0 ? CLOSED_STEP : 0)}>
          {asked === 0 ? "Show closed" : "Hide closed"}
        </Button>
        {more && <Button onPress={() => ask(asked + CLOSED_STEP)}>Show more</Button>}
      </div>
    </>
  );
}
