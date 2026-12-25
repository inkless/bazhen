import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useState } from "react";
import { hasId, useProjects } from "../../shell/project.tsx";
import { useRevealedLines } from "../../shell/reveal.ts";
import { navigate, useRoute } from "../../shell/router.tsx";
import { type AgentListRow, useFleet, useTaskTitles } from "../../subjects/fleet.ts";
import { useRoleBook } from "../../subjects/roles.ts";
import { useRenameAgent } from "../agent/rename-request.ts";
import { useClock, useShown } from "../live.ts";
import { FleetList } from "./FleetList.tsx";
import { paceOf } from "./line.ts";

/** How many more ended agents each ask shows, and the most the view gives. */
const ENDED_STEP = 20;
const MOST_ENDED = 200;

const NONE: readonly AgentListRow[] = [];

const openAgent = (id: string) => navigate({ name: "agent", id });

/** The current project's agents in the rail, live. `now` pins the clock their ages are counted to. */
export function RailFleet({ now }: { now?: number }) {
  const live = useFleet();
  const fleet = live.status === "loading" ? undefined : live.data;
  const [asked, setAsked] = useState(0);
  // Read apart from the live agents, so those never load again. Until asked for, it is the same
  // read as theirs, which the page then holds once.
  const past = useFleet(asked === 0 ? undefined : { live: 0, ended: asked });
  const ended = useShown(past)?.ended ?? NONE;
  const { current: project, isOrdered, isRead } = useProjects();
  /** The project drawn, by the id it had first: one just saved gets its group's after. */
  const [drawn, setDrawn] = useState(project?.id);
  if (project?.id !== drawn && (!project || drawn === undefined || !hasId(project, drawn))) {
    setDrawn(project?.id);
  }
  const agents = project?.agents ?? NONE;
  const titles = useTaskTitles();
  const roles = useRoleBook();
  const route = useRoute();
  const rename = useRenameAgent();
  const clock = useClock(paceOf([...agents, ...ended]), now);
  const box = useRevealedLines();
  if (fleet === undefined || !isOrdered || (project === undefined && !isRead)) {
    return (
      <div className="rail-agents" {...box}>
        {live.status === "error" ? (
          <ErrorState message={live.error.message} />
        ) : (
          <Skeleton label="Loading the agents" />
        )}
      </div>
    );
  }
  const { endedCount: count } = fleet;
  const loading = past.status === "loading";
  const rows = asked === 0 ? 0 : ended.length;
  const mayHoldMore = asked < MOST_ENDED && rows >= asked && (count === null || rows < count);
  // Kept while more load, so focus stays on it until what they are is known.
  const more = rows > 0 && (loading || mayHoldMore);
  return (
    <div className="rail-agents" {...box}>
      {live.status === "error" && <ErrorState message={live.error.message} />}
      {/* Drawn afresh for another project, so nothing held or being renamed of the last one stays. */}
      <FleetList
        key={drawn}
        project={project?.name}
        agents={agents}
        read={fleet.agents.length}
        liveCount={fleet.liveCount}
        titles={titles}
        roles={roles}
        now={clock}
        current={route?.name === "agent" ? route.id : undefined}
        onOpen={openAgent}
        onRename={(agent, name) => rename(agent.id, agent.label, name)}
        ended={{
          count,
          asked,
          lines: asked === 0 ? NONE : ended,
          loading,
          problem: asked > 0 && past.status === "error" ? past.error.message : null,
          onToggle: () => setAsked(asked === 0 ? ENDED_STEP : 0),
          onShowMore: more ? () => setAsked(asked + ENDED_STEP) : undefined,
        }}
      />
    </div>
  );
}
