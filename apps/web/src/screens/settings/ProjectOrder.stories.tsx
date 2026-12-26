import { ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { NewProjectContext } from "../../shell/new-project.ts";
import { type Listed, rowsBody } from "../../shell/projects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { ProjectOrder } from "./ProjectOrder.tsx";

export default { title: "Projects in Settings", component: ProjectOrder } satisfies StoryMeta;

const LONG = "a-project-whose-name-is-far-too-long-for-one-line-of-a-phone";

const Over = ({ projects }: { projects: readonly Listed[] }) => (
  <FakeApp serve={() => ({ body: rowsBody(projects) })}>
    <NewProjectContext value={() => undefined}>
      <ShownOnce selector=".programs">
        <div className="settings-body">
          <ProjectOrder />
        </div>
      </ShownOnce>
    </NewProjectContext>
  </FakeApp>
);

/** Three projects in the person's order, with No project moved among them. */
export const Ordered = () => <Over projects={[[1, "lark"], [2, LONG], "none", [3, "fernhill"]]} />;

/** No project made yet. */
export const NoneMade = () => <Over projects={[]} />;
