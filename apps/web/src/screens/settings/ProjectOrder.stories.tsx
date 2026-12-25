import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { NewProjectContext } from "../../shell/new-project.ts";
import { ProjectsProvider } from "../../shell/project.tsx";
import { type Groups, projectsBody, type Saved, savedBody } from "../../shell/projects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { ProjectOrder } from "./ProjectOrder.tsx";

export default { title: "Projects in Settings", component: ProjectOrder } satisfies StoryMeta;

const LONG = "a-project-whose-name-is-far-too-long-for-one-line-of-a-phone";

function Over({ saved, groups = [] }: { saved: readonly Saved[]; groups?: Groups }) {
  const serve = ({ view }: { view: string }) => ({
    body: view === "agents" ? projectsBody(groups) : savedBody(saved),
  });
  return (
    <FakeApp serve={serve}>
      <NewProjectContext value={() => undefined}>
        <ProjectsProvider>
          <ShownOnce selector=".project-order">
            <div className="settings-body">
              <ProjectOrder />
            </div>
          </ShownOnce>
        </ProjectsProvider>
      </NewProjectContext>
    </FakeApp>
  );
}

/** Three projects in the person's order, and two names that agents run under. */
export const WithOthers = () => (
  <Over
    saved={[
      [1, "lark"],
      [2, LONG],
      [3, "fernhill"],
    ]}
    groups={[
      ["birch", [1, 2]],
      ["try-things", [3]],
    ]}
  />
);

/** No project yet, only a name that agents run under. */
export const NoneSaved = () => <Over saved={[]} groups={[["lark", [1, 2]]]} />;
