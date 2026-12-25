import { Button } from "@bazhen/web-ui/Button.tsx";
import { Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import type { ReactNode } from "react";
import { ProjectsProvider } from "../../shell/project.tsx";
import { rowsBody } from "../../shell/projects.fixture.ts";
import { RailLists } from "../../shell/RailLists.tsx";
import type { Serve } from "../../subjects/subjects.fixture.ts";
import { LEAD, roleDefinition, rolesAnswer } from "../../subjects/roles.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { NOW, ago, fleetBody, wireAgent } from "./fleet.fixture.ts";
import { RailFleet } from "./RailFleet.tsx";

export default { title: "Rail fleet", component: RailFleet } satisfies StoryMeta;

const ROLES = [LEAD, roleDefinition("worker")];

/** The rail's agents at its width, over a daemon that answers as `serve` says. */
const Rail = ({ serve }: { serve?: Serve }) => (
  <FakeApp
    roles={ROLES}
    answer={() => rolesAnswer(ROLES)}
    {...(serve === undefined ? {} : { serve })}
  >
    <Surface>
      <ProjectsProvider>
        <RailFleet now={NOW} />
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
  wireAgent(1, { name: "lark-lead", labels: { role: "lead" } }),
  wireAgent(3, { name: "LK-198", activity: "idle", headline: null, stateChangedAt: ago(7200) }),
  wireAgent(4, { name: "fern-1", project: "fernhill", state: "starting", headline: null }),
  wireAgent(5, {
    harness: "codex",
    state: "starting",
    startPhase: "installing",
    headline: null,
  }),
];

const ENDED = [
  wireAgent(8, { state: "closed", stateChangedAt: ago(5400), headline: null }),
  wireAgent(9, { state: "failed", stateChangedAt: ago(90_000), headline: null }),
];

const PROJECTS = rowsBody([
  [1, "lark"],
  [2, "fernhill"],
]);

/** Answers the fleet as `body` makes it. */
const serving =
  (body: ReturnType<typeof fleetBody>): Serve =>
  ({ view }) => ({ body: view === "work.projects" ? PROJECTS : body });

/** The first of two projects: a lead above workers that moved later, one waiting on the person. */
export const Listed = () => <Rail serve={serving(fleetBody(AGENTS, ENDED))} />;

/** The ended agents, shown on request under the live ones. */
export const EndedShown = () => (
  <Pressed names={["Show ended"]}>
    <Rail serve={serving(fleetBody(AGENTS.slice(0, 2), ENDED))} />
  </Pressed>
);

/** No agent running, and none ended. */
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
        [],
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
