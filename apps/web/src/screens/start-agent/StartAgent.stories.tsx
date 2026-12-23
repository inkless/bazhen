import { Overlaid, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { ProjectsProvider } from "../../shell/project.tsx";
import { projectsBody } from "../../shell/projects.fixture.ts";
import { FakeApp, type FakeAppProps } from "../app.fixture.tsx";
import { StartAgent } from "./StartAgent.tsx";

export default {
  title: "Start an agent",
  component: StartAgent,
  overlay: true,
} satisfies StoryMeta;

const role = (key: string, title: string, description: string, needs: string[] = []) => ({
  key,
  title,
  description,
  grants: [],
  singlePerTask: false,
  maxActiveTasks: null,
  needs,
  prompt: "",
  source: "builtin",
});

const ROLES = {
  roles: [
    role("lead", "Lead", "Runs a body of work through other agents and delivers it whole.", [
      "project",
    ]),
    role("worker", "Worker", "Does one task within its brief, plan first, and reports when done."),
    role(
      "reviewer",
      "Reviewer",
      "Reviews a change against its brief and the project's standards, and changes nothing.",
    ),
  ],
  problems: [],
  notices: [],
};

const answer = (path: string) =>
  path === "/v1/roles" ? ROLES : Promise.reject(new Error("no daemon"));

const folder = (path: string) => ({
  id: `dir_${path}`,
  folder: path,
  usedAt: "2026-12-20T10:00:00Z",
});

const FOLDERS = {
  fields: { folderCount: 2, tooLongCount: 0 },
  lists: {
    folders: [
      folder("/home/ana/src/lark/packages/protocol/src/generated"),
      folder("/home/ana/src/lark"),
    ],
  },
};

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

/** With folders used lately, which it offers under Directory. */
export const Recent = () => (
  <Opened
    serve={({ view }) => {
      if (view === "recent_folders") return { body: FOLDERS };
      return view === "agents" ? { body: projectsBody([["lark", [1]]]) } : undefined;
    }}
  />
);
