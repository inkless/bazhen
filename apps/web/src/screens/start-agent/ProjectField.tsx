import { type KeyboardEvent, useState } from "react";
import { type Project, projectName } from "../../shell/project.tsx";
import { foundByName } from "../../subjects/place.ts";
import { PickField, usePick } from "./PickField.tsx";

/** What choosing `project` means: a folder of this computer to give, or the agents it has. */
function noteOf({ isNone, agents }: Project, isRemote: boolean): string | null {
  if (isNone) return isRemote ? null : "Pick a directory";
  if (agents.length === 0) return "No agents running";
  return `${agents.length} agent${agents.length === 1 ? "" : "s"}`;
}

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
  const pick = usePick(isAsked);
  return (
    <div className="start-agent-field start-agent-pick start-agent-project">
      <PickField
        label="Project"
        chosen={current?.name ?? (isAsked ? "Choose a project" : projectName(""))}
        isDisabled={isDisabled}
        pick={pick}
      >
        <ProjectList
          choices={choices}
          current={current}
          isRemote={isRemote}
          onChoose={(choice) => {
            pick.close();
            onChoose(choice);
          }}
        />
      </PickField>
    </div>
  );
}

type ProjectListProps = Pick<ProjectFieldProps, "choices" | "current" | "onChoose"> & {
  readonly isRemote: boolean;
};

/** Drawn only while it is open, so each opening starts with no filter. */
function ProjectList({ choices, current, isRemote, onChoose }: ProjectListProps) {
  const [filter, setFilter] = useState("");
  const found = foundByName(choices, filter, ({ name }) => name);
  const onFilterKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    // Enter chooses, and doesn't start the agent as it does in the form's other fields.
    event.preventDefault();
    const [first] = found;
    if (first !== undefined) onChoose(first);
  };
  return (
    <>
      <input
        autoFocus
        aria-label="Filter projects"
        placeholder="Filter projects"
        value={filter}
        autoCapitalize="off"
        autoCorrect="off"
        spellCheck={false}
        onChange={(event) => setFilter(event.target.value)}
        onKeyDown={onFilterKeyDown}
      />
      {found.length === 0 ? (
        <p>No project matches.</p>
      ) : (
        <ul>
          {found.map((choice) => (
            <li key={choice.id}>
              <button
                type="button"
                className="picks"
                aria-current={choice.id === current?.id ? "true" : undefined}
                onClick={() => onChoose(choice)}
              >
                <span className="start-agent-choice">{choice.name}</span>{" "}
                <span className="start-agent-choice-note">{noteOf(choice, isRemote)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
