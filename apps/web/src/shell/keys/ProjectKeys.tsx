import { flushSync } from "react-dom";
import { type Project, useProjects, useSwitchProject } from "../project.tsx";
import { useAppKey } from "./AppKeys.tsx";
import { PROJECT_PLACES, type ProjectAction } from "./table.ts";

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
 * the person's order. It draws nothing.
 */
export function ProjectKeys({ opensAgent, isSwitching, endSwitching }: ProjectKeysProps) {
  const { projects } = useProjects();
  const switchTo = useSwitchProject(opensAgent);
  const choose = (project: Project) => {
    if (isSwitching) flushSync(endSwitching);
    switchTo(project);
  };
  return PROJECT_PLACES.map((place) => (
    <ProjectKey
      key={place}
      action={`project.${place}`}
      project={projects.find((project) => project.place === place)}
      isSwitching={isSwitching}
      choose={choose}
    />
  ));
}

interface ProjectKeyProps {
  readonly action: ProjectAction;
  readonly project: Project | undefined;
  readonly isSwitching: boolean;
  readonly choose: (project: Project) => void;
}

/** One key, taken without a project too: a browser would go to another of its tabs on it. */
function ProjectKey({ action, project, isSwitching, choose }: ProjectKeyProps) {
  useAppKey(
    action,
    () => {
      if (project !== undefined) choose(project);
    },
    isSwitching,
  );
  return null;
}
