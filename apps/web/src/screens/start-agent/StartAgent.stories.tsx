import { Overlaid, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { ProjectsProvider } from "../../shell/project.tsx";
import { projectsBody } from "../../shell/projects.fixture.ts";
import { FakeApp, type FakeAppProps } from "../app.fixture.tsx";
import { shellsBody, wireShell } from "../shells/shells.fixture.ts";
import { StartAgent } from "./StartAgent.tsx";

export default {
  title: "Start an agent",
  component: StartAgent,
  overlay: true,
} satisfies StoryMeta;

const role = (key: string, title: string, description: string) => ({
  key,
  title,
  description,
  grants: [],
  singlePerTask: false,
  maxActiveTasks: null,
  prompt: "",
  source: "builtin",
});

const ROLES = {
  roles: [
    role(
      "coordinator",
      "Coordinator",
      "Runs a body of work through other agents and reports to the human.",
    ),
    role("lead", "Lead", "Owns one task, splits it among workers, and delivers it whole."),
    role("worker", "Worker", "Does one task within its brief, plan first, and reports when done."),
  ],
  problems: [],
  notices: [],
};

const answer = (path: string) =>
  path === "/v1/roles" ? ROLES : Promise.reject(new Error("no daemon"));

const SHELLS = shellsBody([
  wireShell(1, { cwd: "/home/ana/src/lark" }),
  wireShell(2, { cwd: "/home/ana/src/lark/packages/protocol/src/generated" }),
]);

const Opened = ({ serve }: Pick<FakeAppProps, "serve">) => (
  <FakeApp answer={answer} {...(serve === undefined ? {} : { serve })}>
    <ProjectsProvider>
      <Overlaid>
        <StartAgent isOpen onOpenChange={() => undefined} onStarted={() => undefined} />
      </Overlaid>
    </ProjectsProvider>
  </FakeApp>
);

/** As it opens: Start waits for a directory. */
export const Empty = () => <Opened />;

/** With shells open, whose folders it offers under Directory. */
export const Recent = () => (
  <Opened
    serve={({ view }) => {
      if (view === "shells") return { body: SHELLS };
      return view === "agents" ? { body: projectsBody([["lark", [1]]]) } : undefined;
    }}
  />
);
