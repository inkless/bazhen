import { Overlaid, Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { AgentActions } from "./AgentActions.tsx";
import { agentDetails, listedLauncher } from "./agent.fixture.ts";

export default {
  title: "Agent actions",
  component: AgentActions,
  overlay: true,
} satisfies StoryMeta;

/** The dialog of a relaunch that would be the first through its launcher. */
export const FirstRelaunch = () => (
  <Pressed names={["Relaunch…"]}>
    <Overlaid>
      <AgentActions
        {...agentDetails({
          agent: { state: "lost", launcher: "claude-gateway" },
          commands: ["close", "relaunch"],
          launcher: listedLauncher(),
        })}
      />
    </Overlaid>
  </Pressed>
);
