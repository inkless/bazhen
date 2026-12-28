import { useState } from "react";
import { usePinAgent } from "../pin-agent.ts";
import { useProjects } from "../project.tsx";
import { navigate, useRoute } from "../router.tsx";
import { useAppKey } from "./AppKeys.tsx";
import { NONE_SEEN, agentBack, seeAgent } from "./last-agent.ts";
import { stepThrough } from "./step.ts";

/**
 * The keys that open the live agent before or after the one open, of those the rail shows and in its
 * order, and the one that goes back to the agent last shown, of any project. It draws nothing, and
 * is apart from the rail so they work while the rail is hidden, and from the frame so a change of
 * the fleet doesn't draw that again.
 */
export function AgentKeys() {
  const { projects, shown: listed } = useProjects();
  const agents = listed?.agents ?? [];
  const route = useRoute();
  const open = route?.name === "agent" ? route.id : null;
  const [before, setSeen] = useState(NONE_SEEN);
  const seen = seeAgent(before, open);
  if (seen !== before) setSeen(seen);
  const back = agentBack(seen, open);
  const step = (by: 1 | -1) => () => {
    const id = stepThrough(
      agents.map((agent) => agent.id),
      open,
      by,
    );
    if (id !== undefined) navigate({ name: "agent", id });
  };
  const some = agents.length > 0;
  useAppKey("agent.previous", some ? step(-1) : undefined);
  useAppKey("agent.next", some ? step(1) : undefined);
  const live = projects.some((project) => project.agents.some(({ id }) => id === back));
  useAppKey(
    "agent.last",
    back !== null && live ? () => navigate({ name: "agent", id: back }) : undefined,
  );
  const pin = usePinAgent();
  const shown = projects.flatMap((project) => project.agents).find(({ id }) => id === open);
  useAppKey("agent.pin", shown && (() => pin(shown.id, shown.label, !shown.pinned)));
  return null;
}
