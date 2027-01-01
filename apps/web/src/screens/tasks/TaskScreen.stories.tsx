import type { StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useSizeClass } from "../../shell/size.ts";
import { type Serve, wireId } from "../../subjects/subjects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NOW, ago, fleetBody, wireAgent } from "../fleet/fleet.fixture.ts";
import { asksLevel } from "../../subjects/notebook-level.fixture.ts";
import { PICTURE, fileAt, holding, shelving } from "../task-files/task-files.fixture.ts";
import { taken } from "./forms.fixture.ts";
import { TaskScreen } from "./TaskScreen.tsx";
import {
  endedAgent,
  holderRow,
  linkRow,
  namesBody,
  noteRow,
  pastRow,
  pullName,
  readTask,
  subtaskRow,
  taskBody,
  waitRow,
} from "./tasks.fixture.ts";

export default { title: "Task screen", component: TaskScreen } satisfies StoryMeta;

const FLEET = fleetBody([
  wireAgent(1, { name: "lark-lead" }),
  wireAgent(2, { name: "LK-214", needsYou: true, activity: "needs_approval" }),
]);

/** Answers a task's files and their notebook levels, as a task's page reads both. */
const withLevels = (
  files: Parameters<typeof holding>[0],
  texts: Parameters<typeof holding>[1] = {},
  more = false,
) => {
  const shelves = shelving(files, texts);
  const rest = holding(files, texts, more);
  return (path: string) => (asksLevel(path) ? shelves(path) : rest(path));
};

/** Agents that have ended; Bazhen has no agent for any other the fleet doesn't list. */
const NAMES = namesBody(endedAgent(7), { ...endedAgent(8), label: "@LK-198 (000008)" });

/** The screen as the window's size has it, with the task's view answered by `task`, and the fleet's by `fleet`. */
const Shown = ({
  task,
  id = wireId("task", 1),
  fleet = { body: FLEET },
  answer = taken,
}: {
  task: ReturnType<Serve>;
  /** What the address names it by: its short id where it has one, or the screen goes there. */
  id?: string;
  fleet?: ReturnType<Serve>;
  answer?: (path: string) => unknown;
}) => (
  <FakeApp
    answer={answer}
    serve={({ view }) =>
      view === "agents" ? fleet : view === "agent_names" ? { body: NAMES } : task
    }
  >
    <TaskScreen id={id} size={useSizeClass()} now={NOW} />
  </FakeApp>
);

const FULL = readTask({
  card: {
    shortId: "LK-214",
    stands: "held",
    createdBy: wireId("agent", 1),
    parentTaskId: wireId("task", 9),
    parentShortId: "LK-207",
    parentTitle: "Notes open in two windows at once",
    project: "lark",
  },
  links: [
    linkRow(431, {
      name: pullName(431),
      labels: [
        { text: "CI failing", tone: "danger" },
        { text: "changes requested", tone: "caution" },
        { text: "p1", tone: "neutral" },
      ],
    }),
    linkRow(432, {
      name: pullName(432),
      labels: [{ text: "approved, waits for the freeze to end", tone: "attention" }],
      notReadSince: ago(20 * 60),
    }),
    linkRow(430, { name: pullName(430), labels: [{ text: "merged", tone: "positive" }] }),
    linkRow(428),
  ],
  holders: [holderRow(2)],
  past: [pastRow(8, "agent_closed")],
  subtasks: [
    subtaskRow(3, { shortId: "LK-216", title: "Say which window won" }),
    subtaskRow(5, { shortId: "LK-218", title: "Try it on two phones", stands: "put_off" }),
    subtaskRow(2, { shortId: "LK-215", title: "Merge step by step", state: "done", stands: null }),
    subtaskRow(4, {
      shortId: "LK-217",
      title: "Lock the note while it saves",
      state: "cancelled",
      stands: null,
    }),
  ],
  openBelow: [{ id: wireId("task", 3), shortId: "LK-216", title: "Say which window won" }],
  notes: [
    noteRow(1, {
      agentId: wireId("agent", 1),
      preset: "lead",
      text: "The merge step passes.\n\nLeft to do:\n- say which window won\n- the reload test",
    }),
    noteRow(9, { text: "Keep the last writer's cursor where it was." }),
  ],
});

const PAGE_BEFORE = "files/what-the-page-looked-like-before-the-merge-step.png";

const FILES = [
  fileAt("plan.md", { modifiedAt: ago(240) }),
  fileAt("notes.md", { bytes: 6_540 }),
  fileAt("handoff.md", { bytes: 3_080 }),
  fileAt(PAGE_BEFORE, { bytes: 217_000 }),
  fileAt("scratch/run.log", { bytes: 1_468_006, modifiedAt: ago(10_800) }),
];

/** An open task with everything a task can have, and more files than are listed. */
export const Open = () => (
  <Shown task={{ body: taskBody(FULL) }} id="LK-214" answer={withLevels(FILES, {}, true)} />
);

/** A task whose folder holds a few of its own files and a trial folder of many more. */
const OWN_FILES = [
  "plan.md",
  "brief.md",
  "notes.md",
  "checklist.md",
  "summary.md",
  ...Array.from({ length: 54 }, (_, n) => `draft-${String(n + 1).padStart(2, "0")}.md`),
];
const TRIAL_FILES = Array.from(
  { length: 187 },
  (_, n) => `trial-run/sample-${String(n + 1).padStart(3, "0")}.md`,
);
const MANY_FILES = [...OWN_FILES, ...TRIAL_FILES].map((path) =>
  fileAt(path, { bytes: 1_200 + path.length * 37, modifiedAt: ago(300 + path.length * 17) }),
);

/** Files over a page: its own files, and the trial folder closed rather than listed. */
export const ManyFiles = () => (
  <Shown
    task={{
      body: taskBody(
        readTask({
          card: {
            shortId: "LK-214",
            title: "Check the trial run's files",
            brief: "Keep the few files this task needs, and leave the trial folder for later.",
            stands: "held",
            createdBy: wireId("agent", 1),
            project: "lark",
          },
          holders: [holderRow(2)],
        }),
      ),
    }}
    id="LK-214"
    answer={withLevels(MANY_FILES)}
  />
);

const FEW = readTask({
  card: { shortId: "LK-219", title: "Say who else has the note open", project: "lark" },
  links: [linkRow(440, { labels: [{ text: "draft", tone: "neutral" }] })],
  subtasks: [subtaskRow(6, { shortId: "LK-220", title: "Draw the names" })],
  waitsOn: [waitRow(3, { shortId: "LK-216", title: "Say which window won", stands: "held" })],
});

/** One nobody is on yet, with one of each thing, that waits for another task. */
export const Few = () => (
  <Shown task={{ body: taskBody(FEW) }} id="LK-219" answer={withLevels(FILES.slice(0, 1), {})} />
);

const PARTS = [
  "Merge step by step",
  "Say which window won",
  "Lock the note while it saves, so that a second window neither loses what was typed nor waits for it",
  "Try it on two phones",
  "Replay the edits of a day",
];

/** A task of thirty parts, the open ones first: the rest show at a press. */
export const ManySubtasks = () => (
  <Shown
    task={{
      body: taskBody(
        readTask({
          ...FULL,
          past: [],
          pastCount: 0,
          subtaskCount: 30,
          subtaskDoneCount: 26,
          subtasks: Array.from({ length: 30 }, (_, n) =>
            subtaskRow(n + 10, {
              shortId: `LK-${n + 220}`,
              title: PARTS[n % PARTS.length] ?? "",
              ...(n < 4
                ? { stands: n < 2 ? "held" : "available" }
                : { state: "done", stands: null }),
            }),
          ),
        }),
      ),
    }}
    id="LK-214"
    answer={withLevels(FILES, {})}
  />
);

const LONG = `Two windows can have the same note open. When both save, the second one wins, and whoever typed in the first loses it. Nothing says so until a reload.

## What should happen

- Edits from both windows are merged as they arrive, paragraph by paragraph.
- If both changed the **same** paragraph, the later one stays, and the earlier one is kept under it, marked, until someone picks.
- The cursor stays where it was. No reload, and no dialog while typing.

## How to know it works

1. Open one note in two windows and type in both for a minute, offline and online.
2. Every word is in both windows within two seconds of the last key.
3. \`make replay\` gives the same note from the same edits, in any order.

## Where to look

The save queue in \`sync/queue.ts\` already keeps edits in order. The merge belongs behind it, not before it. [The plan](plan.md) has the steps.

![The page before the merge step](files/what-the-page-looked-like-before-the-merge-step.png)

\`\`\`ts
queue.on("edit", (edit) => note.merge(edit));
\`\`\`

| Paragraph changed in | Is kept       |
| -------------------- | ------------- |
| one window           | as it is      |
| both windows         | the later one |
`;

/** A long brief, folded, and a note drawn as its writer laid it out. */
export const LongBrief = () => (
  <Shown
    task={{
      body: taskBody(
        readTask({
          card: { shortId: "LK-214", stands: "held", brief: LONG, project: "lark" },
          holders: [holderRow(1)],
          notes: [
            noteRow(1, {
              agentId: wireId("agent", 1),
              preset: "worker",
              text: "The merge step passes; see [the plan](plan.md).\n\n**Left to do**\n- [x] say which window won\n- [ ] the reload test, in `sync/reload.test.ts`\n\n```sh\nmake replay ARGS=two-windows\n```",
            }),
          ],
        }),
      ),
    }}
    id="LK-214"
    answer={withLevels(FILES.slice(0, 4), { [PAGE_BEFORE]: PICTURE })}
  />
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
          card: {
            shortId: "LK-198",
            state: "done",
            stands: null,
            finishedAt: ago(600),
            finishedBy: { agentId: wireId("agent", 1) },
            note: "Merged; both windows keep up.",
          },
          past: [pastRow(1, "task_finished"), pastRow(2, "unassigned")],
        }),
      ),
    }}
    id="LK-198"
    answer={withLevels(FILES.slice(0, 2), {})}
  />
);

/** Done by agents that have closed since, with a note whose author nobody recorded. */
export const ByClosedAgents = () => (
  <Shown
    task={{
      body: taskBody(
        readTask({
          card: {
            shortId: "LK-198",
            state: "done",
            stands: null,
            finishedAt: ago(7200),
            finishedBy: { agentId: wireId("agent", 8) },
            note: "Merged; both windows keep up.",
          },
          past: [pastRow(8, "task_finished"), pastRow(7, "agent_closed")],
          notes: [
            noteRow(1, {
              agentId: wireId("agent", 8),
              preset: "worker",
              text: "The reload test passes.",
            }),
            noteRow(2, { agentId: wireId("agent", 9), text: "Started from the old save queue." }),
            noteRow(3, { text: "Keep the last writer's cursor where it was." }),
          ],
        }),
      ),
    }}
    id="LK-198"
  />
);

/** Text and lists cut short, and words longer than their line. */
export const CutShort = () => (
  <Shown
    task={{
      body: taskBody(
        readTask({
          card: {
            title: "x".repeat(200),
            brief: "Read every line. ".repeat(80),
            briefCut: true,
            parentTaskId: wireId("task", 9),
            parentShortId: "LK-207",
            parentTitle: "w".repeat(200),
            project: "v".repeat(60),
          },
          waitsOn: [waitRow(3, { shortId: "LK-216", title: "u".repeat(200) })],
          waitsOnCount: 12,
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
  <Shown task={{ body: taskBody(FULL) }} id="LK-214" fleet={{ gone: "too_large" }} />
);

/** An address of no task. */
export const Missing = () => <Shown task={{ gone: "not_found" }} />;

/** The daemon can't build the view now. */
export const Unavailable = () => <Shown task={{ gone: "unavailable" }} />;
