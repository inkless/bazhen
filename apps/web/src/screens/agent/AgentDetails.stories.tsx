import { Pressed, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { FakeApp } from "../app.fixture.tsx";
import { inShort } from "../fleet/background.ts";
import { AgentDetails, type AgentDetailsProps } from "./AgentDetails.tsx";
import {
  AWAY_MESSAGES,
  EVERY_MESSAGE,
  MESSAGES,
  NOW,
  agentDetails,
  ago,
  backgroundItem,
  contextUse,
  listedLauncher,
  mailOf,
} from "./agent.fixture.ts";
import { TOLD } from "../presets/agent-text.fixture.ts";

export default { title: "Agent details", component: AgentDetails } satisfies StoryMeta;

const LONG = `The plan is signed off, so take the cursor bug.

Start from the failing test in replay.test.ts. Two things to know:
1. The snapshot holds the cursor since yesterday.
2. https://example.com/a-very-long-address/that-has-no-space-in-it/to-break-a-line-at/anywhere`;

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
        effort: "high",
        tasks: [
          { taskId: "task_1", shortId: "LK-214", title: "Sync conflicts resolve without a reload" },
        ],
      },
      mail: mailOf(MESSAGES, { count: 14 }),
    })}
  />
);

/** It keeps notes of its own in a folder that was set on it, with nothing in it so far. */
export const NotesOfItsOwn = () => (
  <Panel
    {...agentDetails({
      agent: {
        preset: null,
        notes: { folder: "lark/notes/tide-tables", presetFolder: null, isEmpty: true },
      },
      onSetNotes: () => Promise.resolve(null),
    })}
  />
);

/** It has no folder for its notes, and one can be set. */
export const NoNotesFolder = () => (
  <Panel
    {...agentDetails({
      agent: { preset: null, notes: { folder: null, presetFolder: null, isEmpty: false } },
      onSetNotes: () => Promise.resolve(null),
    })}
  />
);

/** The folder of its notes while it is changed: a field of its own line, and what an empty one does. */
export const ChangingTheNotesFolder = () => (
  <Pressed names={["Change"]}>
    <Panel
      {...agentDetails({
        agent: {
          preset: "lead",
          notes: { folder: "lark/leads/wren", presetFolder: "lark/leads/wren", isEmpty: false },
        },
        onSetNotes: () => Promise.resolve(null),
      })}
    />
  </Pressed>
);

/** A size worked out is said with "about"; Codex's percent is of its window, so that is all it says. */
export const ContextSizes = () => (
  <>
    <Panel
      {...agentDetails({
        agent: { context: contextUse({ percent: 65, tokens: 260_000, shortensAt: null }) },
      })}
    />
    <Panel
      {...agentDetails({
        agent: {
          harness: "codex",
          model: "gpt-6",
          context: contextUse({
            harness: "codex",
            percent: 50,
            tokens: 129_000,
            windowTokens: 258_400,
          }),
        },
      })}
    />
  </>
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
        preset: null,
        startedBy: null,
        project: null,
        context: null,
        lastStartedAt: null,
      },
      commands: ["close"],
    })}
  />
);

/** An opencode agent with a session on its screen that lacks the agent's mode. */
export const NeedsYou = () => (
  <Panel
    {...agentDetails({
      agent: {
        harness: "opencode",
        model: "some-provider/some-model",
        waitsOn:
          "A session on its screen doesn't have this agent's mode and instructions yet. Bazhen keeps trying. Until then your own opencode settings decide there, or the mode it had before.",
      },
      activity: "waiting_input",
    })}
  />
);

/** Lost: it can be relaunched or removed, and force closed once a close couldn't be confirmed. */
export const Lost = () => (
  <Panel
    {...agentDetails({
      agent: { state: "lost", context: contextUse({ percent: 97, tokens: 291_000 }) },
      commands: ["close", "relaunch"],
      closeUnconfirmed: true,
    })}
  />
);

/** Started through a launcher that has changed since: a respawn runs it as it is now. */
export const ThroughLauncher = () => (
  <Panel
    {...agentDetails({
      agent: { launcher: "claude-gateway", model: "some-model", context: null, tokensHeld: null },
      launcher: listedLauncher({ started: "changed" }),
    })}
  />
);

const awayWhile = (connection: object) => (
  <FakeApp answer={() => connection}>
    <Panel
      {...agentDetails({
        agent: {
          harness: "opencode",
          launcher: "devbox",
          model: "some-provider/some-model",
          remote: { folder: "/workspace/app" },
          away: "its command said: the computer is off",
          context: null,
          tokensHeld: null,
        },
        launcher: listedLauncher({
          name: "devbox",
          harness: "opencode",
          command: ["devbox-where"],
          connect: ["devbox-up"],
          remote: true,
          started: "yes",
        }),
        activity: "unknown",
        isRemote: true,
      })}
    />
  </FakeApp>
);

/** One on another computer, which can't be reached. */
export const Remote = () => awayWhile({ state: "none" });

/** The same while a person has the way there opened. */
export const RemoteConnecting = () => awayWhile({ state: "connecting", forSeconds: 80 });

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

/** The messages open: from the person, from Bazhen, to itself, and one each waiting, refused and not delivered. */
export const Messages = () => (
  <Pressed names={["Agent messages 7 · last 10s"]}>
    <Panel {...agentDetails({ mail: mailOf(EVERY_MESSAGE) })} />
  </Pressed>
);

/** The messages open, to and from an agent of another computer. */
export const MessagesAway = () => (
  <Pressed names={["Agent messages 4 · last 12s"]}>
    <Panel {...agentDetails({ mail: mailOf(AWAY_MESSAGES) })} />
  </Pressed>
);

/** The messages open, those sent through Bazhen not read. */
export const MessagesUnread = () => (
  <Pressed names={["Agent messages 2+ · last 30s"]}>
    <Panel {...agentDetails({ mail: mailOf(MESSAGES, { unread: "the daemon is busy" }) })} />
  </Pressed>
);

/** The newest messages open, with older ones to ask for. */
export const MessagesOlder = () => (
  <Pressed names={["Agent messages 213 · last 10s"]}>
    <Panel {...agentDetails({ mail: mailOf(EVERY_MESSAGE, { count: 213, older: "idle" }) })} />
  </Pressed>
);

/** The same, once older ones couldn't be read. */
export const MessagesOlderUnread = () => (
  <Pressed names={["Agent messages 213 · last 10s"]}>
    <Panel
      {...agentDetails({
        mail: mailOf(EVERY_MESSAGE, { count: 213, older: { why: "the daemon is busy" } }),
      })}
    />
  </Pressed>
);

/** Two messages open: one sent through Bazhen, and one of SendMessage's whose end wasn't kept. */
export const MessagesWhole = () => (
  <FakeApp answer={() => ({ text: LONG, cut: true })}>
    <Pressed
      names={[
        "Agent messages 7 · last 10s",
        `From agent @lark-lead10sWaiting ${EVERY_MESSAGE[0]?.summary}`,
        `From agent @lark-lead30sSendMessage ${MESSAGES[0]?.summary}`,
      ]}
      until=".agent-message-summary"
    >
      <Panel {...agentDetails({ mail: mailOf(EVERY_MESSAGE) })} />
    </Pressed>
  </FakeApp>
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

/** Started as a preset whose text is another one today, and with no text at all. */
export const StartedAs = () => (
  <>
    <Panel {...agentDetails({ agent: { told: { status: "ready", answer: TOLD.changed } } })} />
    <Panel
      {...agentDetails({
        agent: { preset: null, told: { status: "ready", answer: TOLD.nothing } },
      })}
    />
  </>
);

const SUITE = backgroundItem("shell");
const LOOK = backgroundItem("job", {
  id: "j1",
  title: "Look at the build",
  nextAt: ago(-900),
  repeats: true,
});

/** The least it has in the background: each on its own. */
export const InTheBackground = () => (
  <Panel
    {...agentDetails({
      activity: "idle",
      background: { items: [SUITE, LOOK], asOf: ago(720), live: false },
      mail: mailOf(MESSAGES, { count: 14 }),
    })}
  />
);

/** Codex tells of each change as it comes, so nothing says how old it is; and it doesn't go on by itself. */
export const InTheBackgroundOfCodex = () => (
  <Panel
    {...agentDetails({
      agent: { harness: "codex", model: "gpt-6" },
      activity: "idle",
      background: {
        items: [backgroundItem("shell", { title: null, command: "pnpm dev --port 5173" })],
        asOf: null,
        live: true,
      },
      mail: mailOf(MESSAGES, { count: 14 }),
    })}
  />
);

const LONG_RUN = backgroundItem("shell", {
  command: "tools/turn.sh LK-214 && make test-real ARGS='rust --test sync' 2>&1 | tail -60",
});

const MANY = [
  LONG_RUN,
  backgroundItem("shell", { id: "b2", title: null, command: "tools/wait-checks.sh 1763" }),
  backgroundItem("shell", { id: "b3", title: "Build the gallery", command: "make gallery-build" }),
  backgroundItem("monitor", {
    id: "b4",
    title: "Errors in the log",
    command: "tail -F build.log | grep -i error",
  }),
  backgroundItem("subagent", { id: "b5", title: "Read the sync protocol" }),
  LOOK,
];

const Many = ({ id, asOf }: { id: string; asOf: string | null }) => (
  <Panel
    {...agentDetails({
      agent: { id },
      activity: "idle",
      background: { items: MANY, asOf, live: false },
      mail: mailOf(MESSAGES, { count: 14 }),
    })}
  />
);

/** More than two, folded under how many of each there are. */
export const ManyInTheBackground = () => <Many id="agent_folded" asOf={ago(720)} />;

/** The same opened, with all of one command, after the daemon restarted: how old it is isn't known. */
export const ManyInTheBackgroundOpened = () => (
  <Pressed
    names={[`In the background ${inShort(MANY, NOW)}`, `${LONG_RUN.title}shell${LONG_RUN.command}`]}
  >
    <Many id="agent_opened" asOf={null} />
  </Pressed>
);
