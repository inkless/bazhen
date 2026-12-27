import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useProjects } from "../../shell/project.tsx";
import { useRevealedLines } from "../../shell/reveal.ts";
import { navigate, useRoute } from "../../shell/router.tsx";
import { type AgentListRow, useFleet } from "../../subjects/fleet.ts";
import { usePresetBook } from "../../subjects/presets.ts";
import { useRenameAgent } from "../agent/rename-request.ts";
import { useClock } from "../live.ts";
import { FleetList } from "./FleetList.tsx";
import { paceOf } from "./line.ts";

const NONE: readonly AgentListRow[] = [];

const openAgent = (id: string) => navigate({ name: "agent", id });

/** The current project's agents in the rail, live. `now` pins the clock their ages are counted to. */
export function RailFleet({ now }: { now?: number }) {
  const live = useFleet();
  const fleet = live.status === "loading" ? undefined : live.data;
  const why = live.status === "error" ? `Couldn't read the fleet: ${live.error.message}` : null;
  const { current: project, isOrdered } = useProjects();
  const agents = project?.agents ?? NONE;
  const presets = usePresetBook();
  const route = useRoute();
  const rename = useRenameAgent();
  const clock = useClock(paceOf(agents), now);
  const box = useRevealedLines();
  if (fleet === undefined || !isOrdered || project === undefined) {
    return (
      <div className="rail-agents" {...box}>
        {why === null ? <Skeleton label="Loading the agents" /> : <ErrorState message={why} />}
      </div>
    );
  }
  return (
    <div className="rail-agents" {...box}>
      {why !== null && <ErrorState message={why} />}
      {/* Drawn afresh for another project, so nothing held or being renamed of the last one stays. */}
      <FleetList
        key={project.id}
        project={project.name}
        agents={agents}
        read={fleet.agents.length}
        liveCount={fleet.liveCount}
        presets={presets}
        now={clock}
        current={route?.name === "agent" ? route.id : undefined}
        onOpen={openAgent}
        onRename={(agent, name) => rename(agent.id, agent.label, name)}
      />
    </div>
  );
}
