import { type Project, useProjects, useSwitchProject } from "../project.tsx";
import { useAppKey } from "./AppKeys.tsx";
import { PROJECT_PLACES, type ProjectAction } from "./table.ts";

export interface ProjectKeysProps {
  /** Whether a switch opens the project's first agent, as the switcher's does at this size. */
  readonly opensAgent: boolean;
}

/**
 * The keys that switch to each of the first nine projects the person saved, by its place in their
 * order. It draws nothing.
 */
export function ProjectKeys({ opensAgent }: ProjectKeysProps) {
  const { projects } = useProjects();
  const switchTo = useSwitchProject(opensAgent);
  return PROJECT_PLACES.map((place) => (
    <ProjectKey
      key={place}
      action={`project.${place}`}
      project={projects.find((project) => project.place === place)}
      switchTo={switchTo}
    />
  ));
}

interface ProjectKeyProps {
  readonly action: ProjectAction;
  readonly project: Project | undefined;
  readonly switchTo: (project: Project) => void;
}

/** One key, taken without a project too: a browser would go to another of its tabs on it. */
function ProjectKey({ action, project, switchTo }: ProjectKeyProps) {
  useAppKey(action, () => {
    if (project !== undefined) switchTo(project);
  });
  return null;
}
