import { useFleet } from "../../subjects/fleet.ts";
import { navigate, useRoute } from "../router.tsx";
import { useAppKey } from "./AppKeys.tsx";
import { stepThrough } from "./step.ts";

/**
 * The keys that open the live agent before or after the one open, in the fleet's order. It draws
 * nothing, and is apart from the rail so they work while the rail is hidden, and from the frame so
 * a change of the fleet doesn't draw that again.
 */
export function AgentKeys() {
  const live = useFleet();
  const route = useRoute();
  const agents = (live.status === "loading" ? undefined : live.data)?.agents ?? [];
  const open = route?.name === "agent" ? route.id : null;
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
  return null;
}
