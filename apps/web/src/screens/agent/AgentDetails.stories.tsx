import { Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { AgentDetails, type AgentDetailsProps } from "./AgentDetails.tsx";
import { EVERY_MESSAGE, MESSAGES, agentDetails, listedLauncher, mailOf } from "./agent.fixture.ts";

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
export const Reported = () => (
  <Panel
    {...agentDetails({
      agent: {
        name: "LK-214",
        label: "@LK-214",
        tasks: [
          { taskId: "task_1", shortId: "LK-214", title: "Sync conflicts resolve without a reload" },
        ],
      },
      mail: mailOf(MESSAGES, { count: 14 }),
    })}
  />
);

/** A one-off you started, which has reported nothing yet: no line for what isn't known. */
export const Unreported = () => (
  <Panel
    {...agentDetails({
      agent: {
        name: "scratch",
        label: "@scratch",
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

/** Started through a launcher that has changed since: a respawn runs it as it is now. */
export const ThroughLauncher = () => (
  <Panel
    {...agentDetails({
      agent: { launcher: "claude-gateway", model: "some-model", contextUsedPercent: null },
      launcher: listedLauncher({ started: "changed" }),
    })}
  />
);

/** One whose terminal can be opened from a terminal window too. */
export const Attachable = () => (
  <FakeApp>
    <Panel
      {...agentDetails({
        agent: {
          attachCommand: "bazhen terminals attach term_0190000000007000800000000000000a",
        },
      })}
    />
  </FakeApp>
);

/** The name's field open in its place. */
export const Renaming = () => (
  <Pressed names={["Rename"]}>
    <Panel {...agentDetails()} />
  </Pressed>
);

/** The messages open: from Bazhen, to itself, and one each waiting, refused and not delivered. */
export const Messages = () => (
  <Pressed names={["Agent messages 6 · last 10s"]}>
    <Panel {...agentDetails({ mail: mailOf(EVERY_MESSAGE) })} />
  </Pressed>
);

/** The messages open, those sent through Bazhen not read. */
export const MessagesUnread = () => (
  <Pressed names={["Agent messages 2+ · last 30s"]}>
    <Panel {...agentDetails({ mail: mailOf(MESSAGES, { unread: "the daemon is busy" }) })} />
  </Pressed>
);

/** The messages open with none sent. */
export const NoMessages = () => (
  <Pressed names={["Agent messages none"]}>
    <Panel {...agentDetails()} />
  </Pressed>
);

/** An agent with no name, called by its project. */
export const Nameless = () => (
  <Panel {...agentDetails({ agent: { name: "", label: "lark (3f9a2c)" } })} />
);
