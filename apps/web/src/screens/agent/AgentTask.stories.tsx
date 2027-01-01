import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type Serve, wireId } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NOW, ago, fleetBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { PLAN, fileAt, holding } from "../task-files/task-files.fixture.ts";
import {
  holderRow,
  linkRow,
  namesBody,
  noteRow,
  pastRow,
  pullName,
  readTask,
  subtaskRow,
  taskBody,
} from "../tasks/tasks.fixture.ts";
import { AgentTask } from "./AgentTask.tsx";

export default { title: "Agent's task", component: AgentTask } satisfies StoryMeta;

const FLEET = fleetBody([
  wireAgent(1, { name: "lark-lead" }),
  wireAgent(2, { name: "LK-214" }),
  wireAgent(3, { name: "LK-215" }),
]);

const FILES = [
  fileAt("handoff.md", { bytes: 3_080, modifiedAt: ago(7_200) }),
  fileAt("notes.md", { bytes: 6_540, modifiedAt: ago(1_500) }),
  fileAt("plan.md", { modifiedAt: ago(240) }),
  fileAt("replay/two-windows.log", { bytes: 91_000, modifiedAt: ago(660) }),
  fileAt("replay/one-window.log", { bytes: 40_200, modifiedAt: ago(900) }),
  fileAt("merge-steps.html", { bytes: 12_400, modifiedAt: ago(3_600) }),
];

/** As wide as Details are, with `task` read as given. */
const Shown = ({
  task,
  isOn = true,
  files = FILES,
}: {
  task: ReturnType<Serve>;
  isOn?: boolean;
  files?: typeof FILES;
}) => (
  <FakeApp
    answer={holding(files, { "plan.md": PLAN })}
    serve={({ view }) => {
      if (view === "agent_names") return { body: namesBody() };
      return view === "agents" ? { body: FLEET } : task;
    }}
  >
    <div style={{ maxWidth: 372, height: 640, overflow: "auto" }}>
      <AgentTask
        agentId={wireId("agent", 2)}
        held={{ taskId: wireId("task", 1), shortId: "LK-214", title: "Sync conflicts" }}
        isOn={isOn}
        size="large"
        now={NOW}
      >
        <p>What is said of the agent itself</p>
      </AgentTask>
    </div>
  </FakeApp>
);

const LINES = ["Two windows can edit one note.", "Merge them as they come in.", "Keep both."];

const BUSY = readTask({
  card: { shortId: "LK-214", stands: "held", brief: [...LINES, ...LINES].join("\n\n") },
  links: [
    linkRow(431, {
      name: pullName(431),
      labels: [
        { text: "CI failing", tone: "danger" },
        { text: "changes requested", tone: "caution" },
      ],
    }),
    linkRow(432, {
      name: pullName(432),
      labels: [
        { text: "CI failing: replay on two windows", tone: "danger" },
        { text: "changes requested by two people", tone: "caution" },
        { text: "waits for the freeze to end on Friday", tone: "attention" },
        { text: "touches the sync tables and their data", tone: "neutral" },
        { text: "4 comments not answered since Monday", tone: "accent" },
        { text: "docs for the merge step are missing", tone: "neutral" },
        { text: "planned for the release after the next", tone: "neutral" },
        { text: "on staging, not in production yet", tone: "positive" },
        { text: "tried on two phones, one tablet is left", tone: "neutral" },
        { text: "larger than most: 1,212 lines", tone: "neutral" },
      ],
    }),
    ...[430, 428, 427].map((n) =>
      linkRow(n, { name: pullName(n), labels: [{ text: "merged", tone: "positive" }] }),
    ),
  ],
  linkCount: 24,
  holders: [holderRow(2)],
  subtasks: [
    ...[3, 4, 5, 6, 7].map((n) =>
      subtaskRow(n, {
        shortId: `LK-${213 + n}`,
        title: "Say which of the two windows won, and why",
      }),
    ),
    subtaskRow(2, { shortId: "LK-215", title: "Merge step by step", state: "done", stands: null }),
  ],
  notes: [
    noteRow(1, {
      agentId: wireId("agent", 2),
      preset: "worker",
      text: "The merge step passes.\n\nLeft to do:\n- say which window won\n- the reload test",
    }),
    noteRow(9, { text: "Keep the last writer's cursor where it was." }),
    noteRow(20),
  ],
});

/** More of each part than Details list. */
export const Busy = () => <Shown task={{ body: taskBody(BUSY) }} />;

/** Just given, with nothing but what was asked for. */
export const New = () => (
  <Shown
    task={{ body: taskBody(readTask({ card: { shortId: "LK-214", stands: "held" } })) }}
    files={[]}
  />
);

/** Finished by the agent. */
export const Done = () => (
  <Shown
    isOn={false}
    task={{
      body: taskBody(
        readTask({
          card: {
            shortId: "LK-214",
            state: "done",
            stands: null,
            note: "Both windows keep every word.",
            finishedAt: ago(1_260),
          },
          past: [pastRow(2, "task_finished")],
        }),
      ),
    }}
  />
);

/** The agent's part is finished, and another goes on with the task. */
export const PartDone = () => (
  <Shown
    isOn={false}
    task={{
      body: taskBody(
        readTask({
          card: { shortId: "LK-214", stands: "held" },
          holders: [holderRow(3)],
          past: [pastRow(2, "completed")],
        }),
      ),
    }}
  />
);

/** The task can't be read, though its page can still be gone to. */
export const Unavailable = () => <Shown task={{ gone: "unavailable" }} />;
