import { Overlaid, Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { NewProjectContext } from "../../shell/new-project.ts";
import { HOME, type Listed, rowsBody } from "../../shell/projects.fixture.ts";
import { FakeApp } from "../app.fixture.tsx";
import { ProjectOrder } from "./ProjectOrder.tsx";

export default {
  title: "Projects in Settings",
  component: ProjectOrder,
  overlay: true,
} satisfies StoryMeta;

const LONG = "a-project-whose-name-is-far-too-long-for-one-line-of-a-phone";
const DEEP = "/srv/worktrees/larkspur-rewrite-the-journal-a0f568ae/larkspur/services/journal";

const LISTED: readonly Listed[] = [
  [1, "lark", `${HOME}/src/lark`],
  [2, LONG, DEEP],
  "none",
  [3, "fernhill", `${HOME}/fernhill`],
];

/** What the daemon says of a change to a project in every story here. */
const BOTH_WRONG = {
  code: "invalid_request",
  message: "folder: ~/fernhil does not exist; prefix: LA is already used by lark",
  fields: [
    { field: "folder", message: "~/fernhil does not exist" },
    { field: "prefix", message: "LA is already used by lark" },
  ],
};
const refuse = () =>
  Promise.reject(Object.assign(new Error(BOTH_WRONG.message), { problem: BOTH_WRONG }));

const Over = ({ projects }: { projects: readonly Listed[] }) => (
  <FakeApp answer={refuse} serve={() => ({ body: rowsBody(projects) })}>
    <NewProjectContext value={() => undefined}>
      <Overlaid>
        <ShownOnce selector=".settings-part">
          <div className="settings-body">
            <ProjectOrder />
          </div>
        </ShownOnce>
      </Overlaid>
    </NewProjectContext>
  </FakeApp>
);

/** Three projects in the person's order, with No project moved among them. */
export const Ordered = () => <Over projects={LISTED} />;

/** The arrows, and for a mouse the handle, in place of each Edit. */
export const Reordering = () => (
  <Pressed names={["Reorder"]}>
    <Over projects={LISTED} />
  </Pressed>
);

/** A project's window. Save, once something is changed, is refused for both fields. */
export const Editing = () => (
  <Pressed names={["Edit fernhill"]}>
    <Over projects={LISTED} />
  </Pressed>
);

/** What Forget project asks first. */
export const Forgetting = () => (
  <Pressed names={["Edit fernhill", "Forget project…"]}>
    <Over projects={LISTED} />
  </Pressed>
);

/** No project made yet. */
export const NoneMade = () => <Over projects={[]} />;
