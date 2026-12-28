import { Select } from "@bazhen/web-ui/Select.tsx";
import { EVERY } from "../../shell/project.tsx";
import { PROJECT_FILTER } from "../../subjects/place.ts";

export type ProjectSwitchProps = {
  /** The projects to choose from, and No project, in the person's order. */
  projects: readonly { readonly id: string; readonly name: string }[];
  selected: string;
  onSelect: (id: string) => void;
};

/** Which project's part of the page is shown, or all of it; nothing where there is no choice. */
export function ProjectSwitch({ projects, selected, onSelect }: ProjectSwitchProps) {
  if (projects.length < 2) return null;
  const isKnown = projects.some(({ id }) => id === selected);
  return (
    <div className="list-page-project">
      <Select
        label="Project"
        choices={[EVERY, ...projects].map(({ id, name }) => ({ id, label: name }))}
        selected={isKnown ? selected : EVERY.id}
        filter={PROJECT_FILTER}
        onSelect={({ id }) => onSelect(id)}
      />
    </div>
  );
}
