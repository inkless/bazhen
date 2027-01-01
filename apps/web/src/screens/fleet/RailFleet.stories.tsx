import { Button } from "@bazhen/web-ui/Button.tsx";
import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect } from "react";
import { EVERY, ProjectsProvider, useProjects } from "../../shell/project.tsx";
import { rowsBody } from "../../shell/projects.fixture.ts";
import { RailLists } from "../../shell/RailLists.tsx";
import type { Serve } from "../../subjects/subjects.fixture.ts";
import { LEAD, presetDefinition, presetsAnswer } from "../../subjects/presets.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NOW, ago, fleetBody, wireAgent } from "./fleet.fixture.ts";
import { RailFleet } from "./RailFleet.tsx";

export default { title: "Rail fleet", component: RailFleet } satisfies StoryMeta;

const PRESETS = [LEAD, presetDefinition("worker")];

/** The rail's agents at its width, over a daemon that answers as `serve` says. */
const Rail = ({ serve, children }: { serve?: Serve; children?: ReactNode }) => (
  <FakeApp
    presets={PRESETS}
    answer={() => presetsAnswer(PRESETS)}
    {...(serve === undefined ? {} : { serve })}
  >
    <Surface>
      <ProjectsProvider>
        <RailFleet now={NOW} />
        {children}
      </ProjectsProvider>
    </Surface>
  </FakeApp>
);

const Surface = ({ children }: { children: ReactNode }) => (
  <div
    style={{ maxWidth: 340, padding: "var(--space-8)", background: "var(--color-surface-rail)" }}
  >
    {children}
  </div>
);

const AGENTS = [
  wireAgent(2, { name: "LK-214", needsYou: true, activity: "needs_approval" }),
  wireAgent(1, { name: "lark-lead", labels: { preset: "lead" } }),
  wireAgent(3, { name: "LK-198", activity: "idle", headline: null, stateChangedAt: ago(7200) }),
  wireAgent(4, { name: "fern-1", project: "fernhill", state: "starting", headline: null }),
  wireAgent(5, {
    harness: "codex",
    state: "starting",
    startPhase: "installing",
    remote: false,
    headline: null,
  }),
];

const LONG = "the-longest-name-of-a-project";

const PROJECTS = rowsBody([
  [1, "lark"],
  [2, "fernhill"],
  [3, LONG],
]);

/** Answers the fleet as `body` makes it. */
const serving =
  (body: ReturnType<typeof fleetBody>): Serve =>
  ({ view }) => ({ body: view === "work.projects" ? PROJECTS : body });

/** The first of two projects: a lead above workers that moved later, one waiting on the person. */
export const Listed = () => <Rail serve={serving(fleetBody(AGENTS))} />;

/** Shows all projects once they are read. */
function ShowAll() {
  const { shown, pick } = useProjects();
  const isDue = shown !== undefined && shown.id !== EVERY.id;
  useEffect(() => {
    if (isDue) pick(EVERY);
  }, [isDue, pick]);
  return null;
}

/** All projects: the pinned agents above them, each with its project, then each one's under its name. */
export const AllProjects = () => (
  <ShownOnce selector=".fleet-group">
    <Rail
      serve={serving(
        fleetBody([
          wireAgent(1, { name: "lark-lead", labels: { preset: "lead" }, pinned: true }),
          ...AGENTS.filter(({ name }) => name !== "lark-lead"),
          wireAgent(6, { name: "taxes", project: "", activity: "idle", headline: null }),
          wireAgent(7, { name: "receipts", project: "", pinned: true, headline: null }),
          wireAgent(8, {
            name: "letters",
            project: LONG,
            activity: "idle",
            pinned: true,
            background: { running: 1, kind: "shell", jobs: 0, nextJobAt: null },
          }),
          wireAgent(9, {
            name: "the-longest-name-of-an-agent",
            project: LONG,
            pinned: true,
            background: { running: 2, kind: "shell", jobs: 0, nextJobAt: null },
          }),
          wireAgent(10, { name: "scratch", project: LONG, labels: {}, pinned: true }),
        ]),
      )}
    >
      <ShowAll />
    </Rail>
  </ShownOnce>
);

/** No agent running. */
export const Empty = () => <Rail serve={serving(fleetBody([]))} />;

const WAYS = { startFirst: <Button variant="primary">Start an agent</Button> };

/** A project with no agents, and the way to its first. */
export const EmptyProject = () => (
  <RailLists ways={WAYS}>
    <Rail
      serve={(asked) =>
        asked.view === "work.projects"
          ? { body: rowsBody([[1, "willow"]]) }
          : serving(fleetBody([]))(asked)
      }
    />
  </RailLists>
);

/** More live agents than the view shows. */
export const Long = () => (
  <Rail
    serve={serving(
      fleetBody(
        Array.from({ length: 12 }, (_, i) => wireAgent(i + 1, { headline: null })),
        { liveCount: 230 },
      ),
    )}
  />
);

/** Before the daemon has answered. */
export const Loading = () => (
  <ShownOnce selector=".skeleton">
    <Rail />
  </ShownOnce>
);
