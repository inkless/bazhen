import { Overlaid, Pressed, ShownOnce, type StoryMeta } from "@bazhen/web-ui/story-kit.tsx";
import { type ReactNode, useEffect, useState } from "react";
import { fakeHost } from "../host/host.fixture.ts";
import { HostContext } from "../host/hooks.ts";
import { fakeSubjects } from "../subjects/subjects.fixture.ts";
import { isApple } from "@bazhen/web-ui/keys.ts";
import { ProjectsProvider, useProjects } from "./project.tsx";
import { type Groups, projectsBody, type Listed, rowsBody } from "./projects.fixture.ts";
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

/** Those of `groups` that have a name, as projects the person made. */
const namedIn = (groups: Groups): readonly Listed[] =>
  groups.flatMap(([name], at) => (name === "" ? [] : [[at + 11, name] as const]));

interface SwitcherProps {
  readonly groups: Groups;
  /** The person's projects; left out, those of `groups` that have a name. */
  readonly listed?: readonly Listed[];
  /** What it is drawn once there is. */
  readonly selector?: string;
  readonly children?: ReactNode;
}

/**
 * The switcher over a daemon whose live agents are `groups`, the second needing the person, and
 * whose projects are `listed`.
 */
function Switcher({
  groups,
  listed = namedIn(groups),
  selector = "button",
  children,
}: SwitcherProps) {
  const [isOpen, setOpen] = useState(false);
  const [{ host, Provide }] = useState(() => ({
    host: fakeHost().host,
    Provide: fakeSubjects(undefined, ({ view }) => ({
      body: view === "agents" ? projectsBody(groups, [2]) : rowsBody(listed),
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

/** Open: two projects with agents, the current one marked, one with none, and No project last. */
export const Open = () => (
  <Pressed names={["Project: lark 2 agents 1 needs you"]} until=".project-filter input:focus">
    <Overlaid>
      <Switcher groups={THREE} listed={[[3, "willow"], ...namedIn(THREE)]} />
    </Overlaid>
  </Pressed>
);

/** More projects than there are keys, in the person's order: No project third, and willow, with no agents, after it. */
const MANY: readonly Listed[] = [
  [1, "fernhill"],
  [2, "lark"],
  "none",
  ...["willow", LONG, "aspen", "birch", "cedar", "dogwood", "elm", "hazel"].map(
    (name, at): Listed => [at + 3, name],
  ),
];

/** Open: the first nine each with its key, and the others with none. */
export const Numbered = () => (
  <Pressed names={["Project: fernhill 1 agent"]} until=".project-filter input:focus">
    <Overlaid>
      <Switcher groups={THREE} listed={MANY} />
    </Overlaid>
  </Pressed>
);

/** Mod's keys going down, once the switcher is there to see it. */
function HoldMod() {
  const { current } = useProjects();
  const isReady = current !== undefined;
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
  <Switcher groups={THREE} listed={MANY} selector=".project-held">
    <HoldMod />
  </Switcher>
);
