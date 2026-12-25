import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type Serve, wireId } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NOW, ago, fleetBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { fileAt, holding } from "../task-files/task-files.fixture.ts";
import { taken } from "./forms.fixture.ts";
import { TaskScreen } from "./TaskScreen.tsx";
import { holderRow, noteRow, pastRow, readTask, subtaskRow, taskBody } from "./tasks.fixture.ts";

export default { title: "Task screen", component: TaskScreen } satisfies StoryMeta;

const FLEET = fleetBody([
  wireAgent(1),
  wireAgent(2, { needsYou: true, activity: "needs_approval" }),
]);

/** The screen, with the task's view answered by `task`, and the fleet's by `fleet`. */
const Shown = ({
  task,
  fleet = { body: FLEET },
  answer = taken,
}: {
  task: ReturnType<Serve>;
  fleet?: ReturnType<Serve>;
  answer?: (path: string) => unknown;
}) => (
  <FakeApp answer={answer} serve={({ view }) => (view === "agents" ? fleet : task)}>
    <TaskScreen id={wireId("task", 1)} now={NOW} />
  </FakeApp>
);

const FULL = readTask({
  card: { ownerAgentId: wireId("agent", 1), parentTaskId: wireId("task", 9) },
  holders: [holderRow(1, "lead"), holderRow(2), holderRow(7, "reviewer")],
  past: [pastRow(1, "unassigned"), pastRow(8, "agent_closed")],
  subtasks: [
    subtaskRow(2, { title: "Merge step by step", state: "done" }),
    subtaskRow(3, { title: "Say which window won" }),
    subtaskRow(4, { title: "Lock the note while it saves", state: "cancelled" }),
  ],
  openBelow: [{ id: wireId("task", 3), title: "Say which window won" }],
  notes: [
    noteRow(1, {
      agentId: wireId("agent", 1),
      role: "lead",
      text: "The merge step passes.\n\nLeft to do:\n- say which window won\n- the reload test",
    }),
    noteRow(9, { text: "Keep the last writer's cursor where it was." }),
  ],
});

const FILES = [
  fileAt("plan.md", { modifiedAt: ago(240) }),
  fileAt("notes.md", { bytes: 6_540 }),
  fileAt("handoff.md", { bytes: 3_080 }),
  fileAt("files/what-the-page-looked-like-before-the-merge-step.png", { bytes: 217_000 }),
  fileAt("scratch/run.log", { bytes: 1_468_006, modifiedAt: ago(10_800) }),
];

/** An open task with everything a task can have, and more files than are listed. */
export const Open = () => (
  <Shown task={{ body: taskBody(FULL) }} answer={holding(FILES, {}, true)} />
);

/** One just made: nobody on it, no notes. */
export const JustMade = () => (
  <Shown task={{ body: taskBody(readTask({ card: { createdAt: ago(0) } })) }} />
);

/** Done: who was on it to the end, what it said, and who left before. */
export const Finished = () => (
  <Shown
    task={{
      body: taskBody(
        readTask({
          card: { state: "done", finishedAt: ago(600), note: "Merged; both windows keep up." },
          past: [pastRow(1, "task_finished"), pastRow(2, "unassigned")],
        }),
      ),
    }}
  />
);

/** Text and lists cut short, and words longer than their line. */
export const CutShort = () => (
  <Shown
    task={{
      body: taskBody(
        readTask({
          card: { title: "x".repeat(200), brief: "Read every line. ".repeat(80), briefCut: true },
          holders: [holderRow(1)],
          holderCount: 24,
          subtasks: [subtaskRow(2, { title: "y".repeat(200) })],
          subtaskCount: 31,
          notes: [noteRow(1, { text: "z".repeat(400), textCut: true })],
          noteCount: 58,
        }),
      ),
    }}
  />
);

/** The task read, the fleet not: its agents have no names. */
export const FleetFailed = () => (
  <Shown task={{ body: taskBody(FULL) }} fleet={{ gone: "too_large" }} />
);

/** An address of no task. */
export const Missing = () => <Shown task={{ gone: "not_found" }} />;

/** The daemon can't build the view now. */
export const Unavailable = () => <Shown task={{ gone: "unavailable" }} />;
