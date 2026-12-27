import { Overlaid, Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ActivityValue } from "@bazhen/protocol/web";
import { AgentActions } from "./AgentActions.tsx";
import { RestartAgent } from "./RestartAgent.tsx";
import { agentDetails } from "./agent.fixture.ts";

export default {
  title: "Restart agent",
  component: RestartAgent,
  overlay: true,
} satisfies StoryMeta;

const actions = (activity: ActivityValue | null) => (
  <AgentActions {...agentDetails({ commands: ["close", "restart", "signal"], activity })} />
);

/** An idle agent's, which restarts it at once. */
export const Idle = () => actions("idle");

/** What is asked of one at work. */
export const AtWork = () => (
  <Pressed names={["Restart…"]}>
    <Overlaid>{actions("working")}</Overlaid>
  </Pressed>
);

/** What is asked of one waiting on a permission, which goes with it. */
export const AskingPermission = () => (
  <Pressed names={["Restart…"]}>
    <Overlaid>{actions("needs_approval")}</Overlaid>
  </Pressed>
);

/** What a restart asks once it was refused, its agent still drawn as idle. */
export const Refused = () => (
  <Overlaid>
    <AgentActions
      {...agentDetails({ commands: ["close", "restart"], activity: "idle", restartRefused: true })}
    />
  </Overlaid>
);

/** What is asked of one that hasn't said what it is doing. */
export const Unknown = () => (
  <Pressed names={["Restart…"]}>
    <Overlaid>{actions(null)}</Overlaid>
  </Pressed>
);
