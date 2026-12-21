import { Overlaid, Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { AgentDetails, type AgentDetailsProps } from "./AgentDetails.tsx";
import { MESSAGES, SHELLS, agentDetails } from "./agent.fixture.ts";

export default { title: "Agent details", component: AgentDetails } satisfies StoryMeta;

/** Details at its panel's width, or the window's where that is less. */
function Panel(props: AgentDetailsProps) {
  return (
    <div style={{ maxWidth: 372 }}>
      <AgentDetails {...props} />
    </div>
  );
}

/** Everything reported, and its messages folded under how many there are. */
export const Reported = () => <Panel {...agentDetails({ messages: MESSAGES, messageCount: 14 })} />;

/** A one-off you started, which has reported nothing yet: no line for what isn't known. */
export const Unreported = () => (
  <Panel
    {...agentDetails({
      agent: {
        name: "scratch",
        state: "starting",
        model: null,
        role: null,
        startedBy: null,
        contextUsedPercent: null,
        lastStartedAt: null,
      },
      commands: ["close"],
    })}
  />
);

/** Lost: it can be relaunched or removed, and force closed once a close couldn't be confirmed. */
export const Lost = () => (
  <Panel
    {...agentDetails({
      agent: { state: "lost", contextUsedPercent: 97 },
      commands: ["close", "relaunch"],
      closeUnconfirmed: true,
    })}
  />
);

/** The name's field open in its place. */
export const Renaming = () => (
  <Pressed names={["Rename"]}>
    <Panel {...agentDetails()} />
  </Pressed>
);

/** The messages open, one refused. */
export const Messages = () => (
  <Pressed names={["Agent messages 14 · last 30s"]}>
    <Panel {...agentDetails({ messages: MESSAGES, messageCount: 14 })} />
  </Pressed>
);

/** The messages open with none sent. */
export const NoMessages = () => (
  <Pressed names={["Agent messages none"]}>
    <Panel {...agentDetails()} />
  </Pressed>
);

/** The close asked for, naming what runs in the shells that close with it. */
export const Closing = () => (
  <Overlaid>
    <Pressed names={["Close…"]}>
      <Panel {...agentDetails({ shells: SHELLS })} />
    </Pressed>
  </Overlaid>
);
