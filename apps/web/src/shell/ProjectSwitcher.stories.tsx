import { Overlaid, Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { useState } from "react";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { ProjectsProvider } from "./project.tsx";
import { type Groups, projectsBody } from "./projects.fixture.ts";
import { ProjectSwitcher } from "./ProjectSwitcher.tsx";

export default {
  title: "Project switcher",
  component: ProjectSwitcher,
  overlay: true,
} satisfies StoryMeta;

const THREE: Groups = [
  ["lark", [1, 2]],
  ["fernhill", [3]],
  ["", [4]],
];

const LONG = "a-project-whose-folder-has-a-name-far-too-long-for-the-bar";

/** The switcher over a daemon whose live agents are `groups`, the second needing the person. */
function Switcher({ groups }: { groups: Groups }) {
  const [{ host, Provide }] = useState(() => ({
    host: fakeHost().host,
    Provide: fakeSubjects(undefined, () => ({ body: projectsBody(groups, [2]) })).Provide,
  }));
  return (
    <HostContext value={host}>
      <Provide>
        <ProjectsProvider>
          <ShownOnce selector="button">
            <ProjectSwitcher opensAgent />
          </ShownOnce>
        </ProjectsProvider>
      </Provide>
    </HostContext>
  );
}

/** The current project, with an agent that needs the person. */
export const Closed = () => <Switcher groups={THREE} />;

/** A name too long for the button. */
export const LongName = () => <Switcher groups={[[LONG, [1]]]} />;

/** Open: three projects, one with no name, the current one marked. */
export const Open = () => (
  <Pressed names={["Project: lark 2 agents 1 needs you"]} until=".project-filter input:focus">
    <Overlaid>
      <Switcher groups={THREE} />
    </Overlaid>
  </Pressed>
);
