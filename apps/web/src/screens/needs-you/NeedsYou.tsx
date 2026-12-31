import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { keepFieldShown } from "@bazhen/web-ui/show-field.ts";
import { useCallback, useEffect, useRef, useState } from "react";
import { useHost } from "../../host/hooks.ts";
import type { NotifyPermission } from "../../host/host.ts";
import { NotebookContext } from "../../shell/addresses.ts";
import { useBeginning } from "../../shell/beginning.ts";
import { Mark } from "../../shell/Mark.tsx";
import { PartContext, usePart } from "../../shell/keys/part.ts";
import { PageHead } from "../../shell/PageHead.tsx";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import { useSizeClass } from "../../shell/size.ts";
import { useAskedPages } from "../../subjects/asked-pages.ts";
import { useAgentTasks } from "../../subjects/fleet.ts";
import { CLOSED_STEP, type NeedsYou, useNeedsYou } from "../../subjects/needs-you.ts";
import { useClock, useShown } from "../live.ts";
import { ClosedRowView, NeedRowView } from "./NeedRowView.tsx";
import { bringBack, screenKeys } from "./cursor.ts";
import { useDrawnRows } from "./drawn-rows.ts";
import { useKeptFocus } from "./kept-focus.ts";
import { Welcome } from "./Welcome.tsx";
import "./needs-you.css";

/** The most closed rows the daemon shows; it refuses to be asked for more. */
export const CLOSED_MAX = 100;

/** How often "how long it waited" moves on, which is as fine as it reads. */
const TICK_MS = 30_000;

/** For how long the foot says that a request nobody answered was refused. */
const DAY_MS = 24 * 60 * 60_000;

const HEADING = "needs-you-heading";

/** How long it says that a key was too early. */
const NOTE_MS = 1000;

/** Whether a key was just too early to be taken, and what to call as one is. */
function useTooEarly() {
  const [isEarly, setEarly] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const say = useCallback(() => {
    setEarly(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setEarly(false), NOTE_MS);
  }, []);
  return [isEarly, say] as const;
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
 * The Needs you screen: the open items and notices in the daemon's order, with how many more there
 * are than it shows, and the latest closed on request. Its keys (`cursor.ts`) go through the open ones
 * and what they offer.
 * One that closes under words the person hasn't sent stays among them until they are done with it.
 * Where nothing is open and Bazhen has nothing in it, it welcomes the person in place of its head;
 * where nothing is open and no closed ones are asked for, it shows the mark.
 * `now` pins the clock its waits are counted from.
 */
export function NeedsYouScreen({ now }: { now?: number }) {
  const [closed, setClosed] = useState(0);
  const needs = useNeedsYou(closed);
  const shown = useShown(needs);
  const tasks = useAgentTasks(needs);
  const pages = useAskedPages();
  const clock = useClock(TICK_MS, now);
  const drawn = useDrawnRows(shown);
  const [isEarly, tooEarly] = useTooEarly();
  const kept = useKeptFocus(drawn, tasks, tooEarly);
  const screen = kept.screen.ref;
  const { part, inside } = usePart(
    (_, on) => (screen.current === null ? {} : screenKeys(screen.current, on, kept.moved)),
    {
      hold: (event) =>
        kept.hold(event) || (event.target instanceof HTMLElement && bringBack(event.target)),
    },
  );
  const isPhone = useSizeClass() === "compact";
  useEffect(() => {
    return isPhone && screen.current !== null ? keepFieldShown(screen.current) : undefined;
  }, [isPhone, screen]);
  const { isEmpty } = useBeginning();
  const isClear = shown?.openCount === 0 && drawn?.length === 0;
  const isWelcome = isClear && isEmpty === true;
  const isMarked = isClear && !isWelcome && closed === 0;
  const isKnown = !isClear || isEmpty !== undefined;

  return (
    <section {...kept.screen} className="needs-you" aria-labelledby={HEADING} {...part}>
      {!isWelcome && (
        <PageHead title="Needs you" id={HEADING}>
          {shown !== undefined && (
            <span className="needs-you-count">
              {shown.openCount}
              <span className="visually-hidden"> open</span>
            </span>
          )}
          <p className="needs-you-scope">
            <span role="status">{isEarly && "Too early, not taken. This is another card."}</span>
            {!isEarly && "All projects, most urgent first"}
          </p>
          <NotifyControl />
        </PageHead>
      )}
      <ScrollPane label="Open and closed needs">
        <div className="needs-you-body">
          {needs.status === "error" && (
            <ErrorState message={`Couldn't read what needs you: ${needs.error.message}`} />
          )}
          {shown === undefined || drawn === undefined || !isKnown ? (
            needs.status !== "error" && <Skeleton label="Loading what needs you" />
          ) : (
            <NotebookContext value={shown.notebook}>
              {isWelcome && <Welcome headingId={HEADING} />}
              {/* One element for both, so the button that shows the closed ones keeps focus. */}
              <div className={isMarked ? "mark-page needs-you-clear" : "needs-you-rows"}>
                {isMarked && <Mark />}
                {isMarked && <p className="mark-page-title">Nothing needs you.</p>}
                {isClear && !isWelcome && !isMarked && <EmptyState title="Nothing needs you." />}
                {!isClear && (
                  <ul className="needs-list" aria-label="Open">
                    <PartContext value={inside}>
                      {drawn.map(({ row, ended }) => (
                        <NeedRowView
                          key={row.id}
                          row={row}
                          ended={ended}
                          task={row.agentId === null ? undefined : tasks.get(row.agentId)}
                          page={pages.get(row.id)}
                          now={clock}
                          early={kept.early}
                        />
                      ))}
                    </PartContext>
                  </ul>
                )}
                <More count={shown.openCount - shown.open.length} />
                <Closed needs={shown} asked={closed} ask={setClosed} now={clock} />
              </div>
            </NotebookContext>
          )}
        </div>
      </ScrollPane>
    </section>
  );
}

/** How many are open past the rows shown, if any are. */
function More({ count }: { count: number }) {
  if (count <= 0) return null;
  return (
    <p className="need-note needs-you-more">
      {count === 1
        ? "1 more is open. It shows here as these close."
        : `${count} more are open. They show here as these close.`}
    </p>
  );
}

/** The closed rows, asked for `CLOSED_STEP` at a time; none until asked. */
function Closed({
  needs,
  asked,
  ask,
  now,
}: {
  needs: NeedsYou;
  asked: number;
  ask: (closed: number) => void;
  now: number;
}) {
  if (needs.closedCount === 0) return null;
  const { closedCount: count, closed } = needs;
  const refused = needs.unansweredAt.filter((at) => now - Date.parse(at) < DAY_MS).length;
  const more =
    asked > 0 &&
    asked < CLOSED_MAX &&
    (count === null || closed.length < count) &&
    closed.length >= asked;
  return (
    <>
      {asked > 0 && (
        <ul className="needs-list" aria-label="Closed">
          {needs.closed.map((row) => (
            <ClosedRowView key={row.id} row={row} now={now} />
          ))}
        </ul>
      )}
      <div className="needs-you-closed">
        <span>
          {refused > 0 && (
            <b className="needs-you-refused">
              {`${refused} refused in the last 24 hours, because nobody answered. `}
            </b>
          )}
          {count === null ? "How many are closed can't be read." : `${count} closed.`}
        </span>
        <Button data-stop="closed" onPress={() => ask(asked === 0 ? CLOSED_STEP : 0)}>
          {asked === 0 ? "Show closed" : "Hide closed"}
        </Button>
        {more && (
          <Button data-stop="more" onPress={() => ask(asked + CLOSED_STEP)}>
            Show more
          </Button>
        )}
      </div>
    </>
  );
}
