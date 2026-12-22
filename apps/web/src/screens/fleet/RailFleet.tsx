import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { navigate, useRoute } from "../../shell/router.tsx";
import { type AgentListRow, useFleet, useTaskTitles } from "../../subjects/fleet.ts";
import { useClock, useShown } from "../live.ts";
import { AgentLines, type AgentLinesProps, FleetList } from "./FleetList.tsx";
import { paceOf } from "./line.ts";

/** How many more ended agents each ask shows, and the most the view gives. */
const ENDED_STEP = 20;
const MOST_ENDED = 200;

const NONE: readonly AgentListRow[] = [];

const openAgent = (id: string) => navigate({ name: "agent", id });

/** The rail's agents, live. `now` pins the clock their ages are counted to. */
export function RailFleet({ now }: { now?: number }) {
  const live = useFleet();
  const fleet = live.status === "loading" ? undefined : live.data;
  const titles = useTaskTitles();
  const route = useRoute();
  const clock = useClock(paceOf(fleet?.agents ?? NONE), now);
  const current = route?.name === "agent" ? route.id : undefined;
  return (
    <>
      {live.status === "error" && <ErrorState message={live.error.message} />}
      {fleet === undefined ? (
        live.status === "loading" && <Skeleton label="Loading the agents" />
      ) : (
        <FleetList
          groups={fleet.groups}
          agents={fleet.agents}
          liveCount={fleet.liveCount}
          titles={titles}
          now={clock}
          current={current}
          onOpen={openAgent}
        >
          <Ended count={fleet.endedCount} titles={titles} current={current} now={now} />
        </FleetList>
      )}
    </>
  );
}

type EndedProps = Pick<AgentLinesProps, "titles" | "current"> & {
  /** How many have ended in all; null when that can't be read. */
  count: number | null;
  now: number | undefined;
};

/** How many agents have ended, and the newest of them on request. */
function Ended(props: EndedProps) {
  const { count } = props;
  const id = useId();
  const [asked, setAsked] = useState(0);
  if (count === 0 && asked === 0) return null;
  return (
    <section aria-labelledby={id}>
      <div className="fleet-list-ended">
        <h3 id={id}>{count === null ? "Ended" : `${count} ended`}</h3>
        <Button
          size="sm"
          variant="quiet"
          aria-expanded={asked > 0}
          onPress={() => setAsked((was) => (was === 0 ? ENDED_STEP : 0))}
        >
          {asked === 0 ? "Show ended" : "Hide ended"}
        </Button>
      </div>
      {asked > 0 && (
        <EndedLines
          {...props}
          asked={asked}
          labelledBy={id}
          onMore={() => setAsked((was) => was + ENDED_STEP)}
        />
      )}
    </section>
  );
}

type EndedLinesProps = EndedProps & { asked: number; labelledBy: string; onMore: () => void };

/** The newest `asked` ended agents, read apart from the live ones so those never load again. */
function EndedLines({ count, asked, now, onMore, ...lines }: EndedLinesProps) {
  const past = useFleet({ live: 0, ended: asked });
  const rows = useShown(past)?.ended;
  const clock = useClock(paceOf(rows ?? NONE), now);
  const loading = past.status === "loading";
  const shown = rows?.length ?? 0;
  const mayHoldMore = asked < MOST_ENDED && shown >= asked && (count === null || shown < count);
  // Kept while more load, so focus stays on it until what they are is known.
  const more = rows !== undefined && (loading || mayHoldMore);

  const box = useRef<HTMLDivElement>(null);
  const pressedAt = useRef<number | null>(null);
  useLayoutEffect(() => {
    if (loading || pressedAt.current === null) return;
    const first = Math.min(pressedAt.current, shown - 1);
    pressedAt.current = null;
    if (more || document.activeElement !== document.body) return;
    box.current?.querySelectorAll<HTMLElement>(".agent-line-open")[first]?.focus();
  }, [loading, more, shown]);

  return (
    <div ref={box}>
      {past.status === "error" && <ErrorState message={past.error.message} />}
      {rows === undefined ? (
        loading && <Skeleton label="Loading the ended agents" />
      ) : (
        <AgentLines {...lines} lines={rows} now={clock} onOpen={openAgent} />
      )}
      {more && (
        <div className="fleet-list-ended">
          <Button
            size="sm"
            isPending={loading}
            onPress={() => {
              pressedAt.current = shown;
              onMore();
            }}
          >
            Show more
          </Button>
        </div>
      )}
    </div>
  );
}
