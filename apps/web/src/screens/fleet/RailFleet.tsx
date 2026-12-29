import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { EVERY, projectOf, useProjects } from "../../shell/project.tsx";
import { usePinAgent } from "../../shell/pin-agent.ts";
import { useRevealedLines } from "../../shell/reveal.ts";
import { navigate, useRoute } from "../../shell/router.tsx";
import { type AgentListRow, useFleet } from "../../subjects/fleet.ts";
import { usePresetBook } from "../../subjects/presets.ts";
import { useRenameAgent } from "../agent/rename-request.ts";
import { useCallback } from "react";
import { useClock } from "../live.ts";
import { type FleetGroup, FleetList, type Unpinned } from "./FleetList.tsx";
import { type FleetRow, paceOf } from "./line.ts";

const NONE: readonly AgentListRow[] = [];

const openAgent = (id: string) => navigate({ name: "agent", id });

/** The agents of the project the rail shows, or of all, live. `now` pins the clock their ages are counted to. */
export function RailFleet({ now }: { now?: number }) {
  const live = useFleet();
  const fleet = live.status === "loading" ? undefined : live.data;
  const why = live.status === "error" ? `Couldn't read the fleet: ${live.error.message}` : null;
  const { projects, shown, isOrdered } = useProjects();
  const agents = shown?.agents ?? NONE;
  const groupOf = useCallback(
    (agent: FleetRow): FleetGroup | undefined => projectOf(projects, agent.project),
    [projects],
  );
  const presets = usePresetBook();
  const route = useRoute();
  const rename = useRenameAgent();
  const pin = usePinAgent();
  const unpin = useCallback(({ id, label }: Unpinned) => pin(id, label, false), [pin]);
  const clock = useClock(paceOf(agents), now);
  const box = useRevealedLines();
  if (fleet === undefined || !isOrdered || shown === undefined) {
    return (
      <div className="rail-agents" {...box}>
        {why === null ? <Skeleton label="Loading the agents" /> : <ErrorState message={why} />}
      </div>
    );
  }
  return (
    <div className="rail-agents" {...box}>
      {why !== null && <ErrorState message={why} />}
      {/* Drawn afresh for another pick, so nothing held or being renamed of the last one stays. */}
      <FleetList
        key={shown.id}
        project={shown.name}
        groupOf={shown.id === EVERY.id ? groupOf : undefined}
        agents={agents}
        read={fleet.agents.length}
        liveCount={fleet.liveCount}
        presets={presets}
        now={clock}
        current={route?.name === "agent" ? route.id : undefined}
        onOpen={openAgent}
        onRename={(agent, name) => rename(agent.id, agent.label, name)}
        onUnpin={unpin}
      />
    </div>
  );
}
