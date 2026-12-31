import type { AgentMessage, NeedRow } from "@bazhen/protocol/web";
import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { FolderFile } from "../../subjects/task-files.ts";
import { useEffect, useState } from "react";
import { StreamsContext } from "../../terminal/streams.ts";
import { fakeStreams } from "../../terminal/terminal.fixture.ts";
import { InARoom } from "../../shell/panel-room.fixture.tsx";
import { usePanels } from "../../subjects/panels.ts";
import type { Serve } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { tasksBody } from "../fleet/fleet.fixture.ts";
import { NO_MORE, inputOf, needRow, needsBody } from "../needs-you/needs.fixture.ts";
import { PAGE, PLAN, fileAt, holding } from "../task-files/task-files.fixture.ts";
import { readTask, taskBody } from "../tasks/tasks.fixture.ts";
import { AgentPanel } from "./AgentPanel.tsx";
import { AgentScreen, type AgentScreenProps } from "./AgentScreen.tsx";
import { LARK, changesOf } from "./changes/changes.fixture.ts";
import {
  NOW,
  ago,
  agentBody,
  messagesPage,
  wireCard,
  wireId,
  wireLive,
  wireMessage,
  wireShell,
} from "./agent.fixture.ts";
import "../../shell/panel-room.css";

export default { title: "Agent screen", component: AgentScreen } satisfies StoryMeta;

const ID = wireId("agent", 1);

const TEXTS = { "about-me.html": PAGE, "plan.md": PLAN };

/** All that a message of SendMessage's says. */
const NEXT = `The plan for the cursor bug is approved, with two changes:
- read the cursor from the snapshot, not from the last event
- keep the old test, and add one for a stream that drops twice

Write to me before you touch the protocol. When you are done:
1. run the checks
2. open the pull request and send me its number`;

/** What went to the agent through Bazhen: an answer of the person's, and what Bazhen told it. */
const MAIL: AgentMessage[] = [
  {
    id: wireId("msg", 1),
    to: ID,
    sender: { kind: "bazhen" },
    text: 'You were given the task "Resume a stream from its cursor".\n\nIts brief is in the task\'s folder.',
    state: "delivered",
    sentAt: ago(5_400),
    settledAt: ago(5_390),
  },
  {
    id: wireId("msg", 2),
    to: ID,
    sender: { kind: "human" },
    text: "Yes, change the replay step too.\nTell me when its tests are green.",
    state: "delivered",
    sentAt: ago(600),
    settledAt: ago(590),
    answers: wireId("attn", 1),
  },
];

/** Answers for the agent's own folder, of `files`, and for its task's, which holds none. */
const answering = (files: readonly FolderFile[] | "never") => (path: string) => {
  if (files === "never") return new Promise(() => undefined);
  if (path.endsWith("/messages")) return messagesPage([wireMessage(1), ...MAIL.toReversed()]);
  if (path.startsWith("/v1/observed-messages/")) return { text: NEXT, cut: false };
  return holding(path.startsWith("/v1/tasks/") ? [] : files, TEXTS)(path);
};

/** Shows the agent's changes, as pressing their button would. */
function ShowChanges() {
  const { open } = usePanels();
  useEffect(() => open("changes", false), [open]);
  return null;
}

/** The screen beside its Details, as a large window has them. */
function Shown({
  serve,
  screen = "> Reading the replay step.\r\n",
  size = "large",
  files = [],
}: {
  serve: Serve;
  screen?: string;
  size?: AgentScreenProps["size"];
  /** What its own folder holds; `never` for one that doesn't answer. */
  files?: readonly FolderFile[] | "never";
}) {
  const [streams] = useState(() => fakeStreams({ screen }));
  const page = <AgentScreen id={ID} size={size} now={NOW} />;
  return (
    <FakeApp serve={serve} answer={answering(files)}>
      <StreamsContext value={streams}>
        <div style={{ display: "flex", flexWrap: "wrap", minHeight: 420 }}>
          <div
            style={{
              display: "flex",
              flexDirection: "column",
              flex: "1 1 320px",
              minWidth: 0,
              height: 420,
            }}
          >
            {size === "compact" ? page : <InARoom>{page}</InARoom>}
          </div>
          <div style={{ flex: "0 1 372px" }}>
            <AgentPanel id={ID} size={size} now={NOW} />
          </div>
        </div>
      </StreamsContext>
    </FakeApp>
  );
}

/** What it runs on, as its harness says it. */
const LIVE = {
  ...wireLive(),
  usage: { model: "Opus 5.6", effort: "high", contextUsedPercent: 47 },
};

/** At work, with a shell and messages. */
export const Running = () => (
  <Shown
    serve={() => ({
      body: agentBody({ live: LIVE, shells: [wireShell(1, "pnpm dev")], observedCount: 1 }),
    })}
  />
);

/** The same on a phone, where its shell is a tab. */
export const OnAPhone = () => (
  <Shown
    size="compact"
    serve={() => ({ body: agentBody({ live: LIVE, shells: [wireShell(1, "pnpm dev")] }) })}
  />
);

const THERE = wireCard({
  harness: "opencode",
  launcher: "devbox",
  model: "some-provider/some-model",
  remote: { folder: "/workspace/app" },
  canOpenShell: false,
});

/** On another computer: with no changes and no shells. */
export const Remote = () => <Shown serve={() => ({ body: agentBody({ card: THERE }) })} />;

/** The same in a compact window. */
export const RemoteOnAPhone = () => (
  <Shown serve={() => ({ body: agentBody({ card: THERE }) })} size="compact" />
);

const OWN = [
  fileAt("plan.md", { modifiedAt: ago(5_400) }),
  fileAt("handoff.md", { bytes: 3_080, modifiedAt: ago(660) }),
  fileAt("about-me.html", { bytes: 1_204, modifiedAt: ago(240) }),
  fileAt("shots/before.png", { bytes: 40_100, modifiedAt: ago(7_200) }),
  fileAt("shots/after.png", { bytes: 41_700, modifiedAt: ago(6_300) }),
  fileAt("questions.md", { bytes: 2_310, modifiedAt: ago(9_000) }),
];

/** A lead without a task, with what it wrote in its own folder. */
export const OwnFiles = () => <Shown files={OWN} serve={() => ({ body: agentBody() })} />;

/** A lead with a task, with its own files under the task. */
export const OwnFilesUnderATask = () => (
  <Shown
    files={OWN.slice(0, 2)}
    serve={({ view }) => {
      if (view === "work.assignments") return { body: tasksBody({ 1: "Merge the log" }) };
      return { body: view === "work.task" ? taskBody(readTask()) : agentBody() };
    }}
  />
);

/** Still starting, held by a dialog only the person can answer, in its terminal. */
export const Held = () => (
  <Shown
    screen={"Do you trust the files in this folder?\r\n\r\n> 1. Yes, proceed\r\n  2. No, exit\r\n"}
    serve={() => ({
      body: agentBody({ card: wireCard({ state: "starting", commands: ["close", "signal"] }) }),
    })}
  />
);

const QUESTION = needRow(wireId("attn", 2), {
  kind: "question",
  label: "Question",
  actions: ["reply", "dismiss"],
  openedAt: ago(240),
  summary: "May two windows keep both versions of a line?",
  asks: [
    {
      question: null,
      options: [
        { label: "Keep both", why: "Nobody loses words", recommended: true },
        { label: "Only the last", why: null, recommended: false },
      ],
      many: false,
    },
  ],
});

const PERMISSION = needRow(wireId("attn", 3), {
  actions: ["allow", "deny"],
  openedAt: ago(60),
  summary: "git push -u origin cursor",
  detail: {
    ...NO_MORE,
    command: "git push -u origin cursor",
    cut: [],
    cwd: "/home/ada/src/lark",
    files: null,
    path: null,
    tool: "Bash",
    input: [inputOf("timeout", "60000")],
  },
});

/** An agent with `rows` open in Needs you, on its task. */
const asking =
  (...rows: NeedRow[]): Serve =>
  ({ view }) => {
    if (view === "needs_you") return { body: needsBody(rows) };
    if (view === "work.assignments") return { body: tasksBody({ 1: "Merge the log" }) };
    return { body: view === "work.task" ? taskBody(readTask()) : agentBody() };
  };

/** With a question of its own in Needs you, which stands over its task. */
export const Asks = () => <Shown serve={asking(QUESTION)} />;

/** The same on a phone. */
export const AsksOnAPhone = () => <Shown size="compact" serve={asking(QUESTION)} />;

/** With all it has open there, one under the other. */
export const AsksMore = () => (
  <Shown
    serve={asking(
      PERMISSION,
      QUESTION,
      needRow(wireId("attn", 4), {
        actions: ["reply", "dismiss"],
        kind: "question",
        label: "Question",
        openedAt: ago(540),
        summary: "What is the release called?",
      }),
    )}
  />
);

/** Lost, to be relaunched or removed. */
export const Lost = () => (
  <Shown
    serve={() => ({
      body: agentBody({
        card: wireCard({
          state: "lost",
          terminalId: null,
          terminalState: null,
          commands: ["close", "relaunch"],
        }),
      }),
    })}
  />
);

/** Its folder can't be listed yet: the rest is drawn, and the files come in once they are read. */
export const FilesToCome = () => <Shown files="never" serve={() => ({ body: agentBody() })} />;

/** An address of no agent. */
export const Missing = () => <Shown serve={() => ({ gone: "not_found" })} />;

/** The daemon can't build the view now. */
export const Unavailable = () => <Shown serve={() => ({ gone: "unavailable" })} />;

/** The agent's terminal with what it changed beside it, in a large window. */
export const BesideItsChanges = () => {
  const [streams] = useState(() => fakeStreams({ screen: "> Three files changed.\r\n" }));
  return (
    <FakeApp
      serve={() => ({ body: agentBody({ shells: [wireShell(1, "pnpm dev")] }) })}
      answer={() => changesOf(LARK)}
    >
      <StreamsContext value={streams}>
        <ShowChanges />
        <InARoom style={{ blockSize: 640 }}>
          <AgentScreen id={ID} size="large" now={NOW} />
        </InARoom>
      </StreamsContext>
    </FakeApp>
  );
};
