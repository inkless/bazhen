import { Select, type SelectChoice } from "@bazhen/web-ui/Select.tsx";
import { type Project, projectName } from "../../shell/project.tsx";
import { foundByName } from "../../subjects/place.ts";

/** What choosing `project` means: a folder of this computer to give, or the agents it has. */
function noteOf({ isNone, agents }: Project, isRemote: boolean): string | null {
  if (isNone) return isRemote ? null : "Pick a directory";
  if (agents.length === 0) return "No agents running";
  return `${agents.length} agent${agents.length === 1 ? "" : "s"}`;
}

interface ProjectChoice extends SelectChoice {
  readonly project: Project;
}

const FILTER = {
  label: "Filter projects",
  find: (choices: readonly ProjectChoice[], typed: string) =>
    foundByName(choices, typed, ({ label }) => label),
  none: "No project matches.",
};

export interface ProjectFieldProps {
  /** The projects and No project, in the person's order. */
  readonly choices: readonly Project[];
  /** What is chosen; undefined where none could be read, or none is chosen yet. */
  readonly current: Project | undefined;
  /** Whether the person is asked for it: its list is open at first. */
  readonly isAsked?: boolean;
  /** Whether the agent is to work on another computer, so in no folder of this one. */
  readonly isRemote?: boolean;
  readonly isDisabled: boolean;
  readonly onChoose: (choice: Project) => void;
}

/** The project chosen, and the list to choose another. */
export function ProjectField({
  choices,
  current,
  isAsked = false,
  isRemote = false,
  isDisabled,
  onChoose,
}: ProjectFieldProps) {
  return (
    <div className="start-agent-project">
      <Select
        label="Project"
        showLabel
        choices={choices.map((project) => ({
          id: project.id,
          label: project.name,
          note: noteOf(project, isRemote),
          project,
        }))}
        selected={current?.id ?? null}
        placeholder={isAsked ? "Choose a project" : projectName("")}
        filter={FILTER}
        isDisabled={isDisabled}
        defaultOpen={isAsked}
        onSelect={({ project }) => onChoose(project)}
      />
    </div>
  );
}
