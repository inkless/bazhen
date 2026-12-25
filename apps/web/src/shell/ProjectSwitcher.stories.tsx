import { Overlaid, Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect, useState } from "react";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { ProjectsProvider, useProjects } from "./project.tsx";
import { type Groups, projectsBody, type Saved, savedBody } from "./projects.fixture.ts";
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

interface SwitcherProps {
  readonly groups: Groups;
  readonly saved?: readonly Saved[];
  /** What it is drawn once there is. */
  readonly selector?: string;
  readonly children?: ReactNode;
}

/**
 * The switcher over a daemon whose live agents are `groups`, the second needing the person, and
 * whose saved projects are `saved`.
 */
function Switcher({ groups, saved = [], selector = "button", children }: SwitcherProps) {
  const [isOpen, setOpen] = useState(false);
  const [{ host, Provide }] = useState(() => ({
    host: fakeHost().host,
    Provide: fakeSubjects(undefined, ({ view }) => ({
      body: view === "agents" ? projectsBody(groups, [2]) : savedBody(saved),
    })).Provide,
  }));
  return (
    <HostContext value={host}>
      <Provide>
        <ProjectsProvider>
          <ShownOnce selector={selector}>
            <ProjectSwitcher
              isCompact={false}
              isOpen={isOpen}
              onOpenChange={setOpen}
              onNew={() => undefined}
            />
            {children}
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

/** With no project, the way to make the first. */
export const First = () => <Switcher groups={[]} />;

/** Open: three projects with agents, one with no name, the current one marked, and a saved one. */
export const Open = () => (
  <Pressed names={["Project: lark 2 agents 1 needs you"]} until=".project-filter input:focus">
    <Overlaid>
      <Switcher groups={THREE} saved={[[1, "willow"]]} />
    </Overlaid>
  </Pressed>
);

/** More projects than there are keys, in the person's order: willow third, with no agents. */
const MANY: readonly Saved[] = [
  [1, "fernhill", "grp_fernhill"],
  [2, "lark", "grp_lark"],
  ...["willow", LONG, "aspen", "birch", "cedar", "dogwood", "elm", "hazel"].map(
    (name, at): Saved => [at + 3, name],
  ),
];

/** Open: the first nine saved ones each with its key, the tenth and the name not saved with none. */
export const Numbered = () => (
  <Pressed names={["Project: fernhill 1 agent"]} until=".project-filter input:focus">
    <Overlaid>
      <Switcher groups={THREE} saved={MANY} />
    </Overlaid>
  </Pressed>
);

/** Mod's keys going down, once the switcher is there to see it. */
function HoldMod() {
  const { current, saved } = useProjects();
  const isReady = current !== undefined && saved.length > 0;
  useEffect(() => {
    if (!isReady) return undefined;
    const both = { ctrlKey: true, shiftKey: true };
    const downs = isApple(navigator.userAgent)
      ? [{ key: "Meta", metaKey: true }]
      : [
          { key: "Control", ctrlKey: true },
          { key: "Shift", ...both },
        ];
    // A turn later, as strict mode has the switcher stop listening and start again as it mounts.
    const pressing = setTimeout(() => {
      for (const down of downs) window.dispatchEvent(new KeyboardEvent("keydown", down));
    });
    return () => clearTimeout(pressing);
  }, [isReady]);
  return null;
}

/** While Mod is held: the first nine, each with its key. */
export const Held = () => (
  <Switcher groups={THREE} saved={MANY} selector=".project-held">
    <HoldMod />
  </Switcher>
);
