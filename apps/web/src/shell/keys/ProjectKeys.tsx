import { flushSync } from "react-dom";
import { type Shown, useProjects, useSwitchProject } from "../project.tsx";
import { useAppKey } from "./AppKeys.tsx";
import { ALL_ACTION, type AppAction, PROJECT_PLACES } from "./table.ts";

export interface ProjectKeysProps {
  /** Whether a switch opens the project's first agent, as the switcher's does at this size. */
  readonly opensAgent: boolean;
  /** Whether the switcher's dialog is open, the one modal they answer in. */
  readonly isSwitching: boolean;
  /** Closes that dialog. */
  readonly endSwitching: () => void;
}

/**
 * The keys that switch to each of the first nine projects, No project among them, by its place in
 * the person's order, and the one that shows them all. It draws nothing.
 */
export function ProjectKeys({ opensAgent, isSwitching, endSwitching }: ProjectKeysProps) {
  const { projects, all } = useProjects();
  const switchTo = useSwitchProject(opensAgent);
  const choose = (shown: Shown) => {
    if (isSwitching) flushSync(endSwitching);
    switchTo(shown);
  };
  const ways = { isSwitching, choose };
  return (
    <>
      <ProjectKey action={ALL_ACTION} shown={all} {...ways} />
      {PROJECT_PLACES.map((place) => (
        <ProjectKey
          key={place}
          action={`project.${place}`}
          shown={projects.find((project) => project.place === place)}
          {...ways}
        />
      ))}
    </>
  );
}

interface ProjectKeyProps {
  readonly action: AppAction;
  readonly shown: Shown | undefined;
  readonly isSwitching: boolean;
  readonly choose: (shown: Shown) => void;
}

/** One key, taken without a project too: a browser would go to another of its tabs on it. */
function ProjectKey({ action, shown, isSwitching, choose }: ProjectKeyProps) {
  useAppKey(
    action,
    () => {
      if (shown !== undefined) choose(shown);
    },
    isSwitching,
  );
  return null;
}
