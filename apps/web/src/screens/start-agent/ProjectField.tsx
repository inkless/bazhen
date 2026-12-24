import { Button } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { type KeyboardEvent, useId, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { Project } from "../../shell/project.tsx";
import type { SavedProject } from "../../subjects/projects.ts";

/** What may be chosen: a project, a new one, or Solo, which is none. */
export interface ProjectChoice {
  readonly id: string;
  readonly name: string;
  /** Its agents, or what choosing it means. */
  readonly note: string;
  /** Its live agents, if any are listed. */
  readonly project?: Project;
  /** It as the person saved it, if they did. */
  readonly saved?: SavedProject;
  /** Whether it can't be chosen, which its note says why. */
  readonly isOff?: boolean;
  /** Whether choosing it makes a project, so it is offered whatever the filter says. */
  readonly isNew?: boolean;
}

export interface ProjectFieldProps {
  readonly choices: readonly ProjectChoice[];
  readonly currentId: string;
  /** What the button says is chosen. */
  readonly label: string;
  /** The id of the words that say what is wrong with the choice, if anything is. */
  readonly describedBy: string | undefined;
  readonly isDisabled: boolean;
  readonly onChoose: (choice: ProjectChoice) => void;
}

/** A button that says the project chosen, and opens the list to choose another under it. */
export function ProjectField(props: ProjectFieldProps) {
  const { choices, currentId, label, describedBy, isDisabled, onChoose } = props;
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const [isOpen, setOpen] = useState(false);
  const close = () => {
    flushSync(() => setOpen(false));
    button.current?.focus();
  };
  return (
    <div className="start-agent-field start-agent-project">
      <span aria-hidden="true" className="start-agent-label">
        Project
      </span>
      <Button
        ref={button}
        aria-expanded={isOpen}
        {...(isOpen ? { "aria-controls": id } : {})}
        {...(describedBy === undefined ? {} : { "aria-describedby": describedBy })}
        isDisabled={isDisabled}
        onPress={() => setOpen(!isOpen)}
      >
        <span className="visually-hidden">Project: </span>
        <span className="start-agent-project-name">{label}</span>
        <Icon name="chevron-down" size="sm" />
      </Button>
      {isOpen && !isDisabled && (
        <ProjectList
          id={id}
          choices={choices}
          currentId={currentId}
          onClose={close}
          onChoose={(choice) => {
            close();
            onChoose(choice);
          }}
        />
      )}
    </div>
  );
}

interface ProjectListProps extends Pick<ProjectFieldProps, "choices" | "currentId" | "onChoose"> {
  readonly id: string;
  readonly onClose: () => void;
}

/** Drawn only while it is open, so each opening starts with no filter. */
function ProjectList({ id, choices, currentId, onChoose, onClose }: ProjectListProps) {
  const [filter, setFilter] = useState("");
  const wanted = filter.trim().toLowerCase();
  const found = choices.filter(
    ({ name, isNew }) => isNew !== true && name.toLowerCase().includes(wanted),
  );
  const offered = wanted === "" ? choices : [...found, ...choices.filter(({ isNew }) => isNew)];
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Escape") return;
    // Escape closes the list alone, and not the dialog it is in.
    event.stopPropagation();
    onClose();
  };
  const onFilterKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    // Enter chooses, and doesn't start the agent as it does in the form's other fields.
    event.preventDefault();
    const first = found.find(({ isOff }) => isOff !== true);
    if (first !== undefined) onChoose(first);
  };
  return (
    <div id={id} className="start-agent-projects" onKeyDown={onKeyDown}>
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
      {found.length === 0 && <p>No project matches.</p>}
      {offered.length > 0 && (
        <ul>
          {offered.map((choice) => (
            <li key={choice.id}>
              <button
                type="button"
                aria-current={choice.id === currentId ? "true" : undefined}
                aria-disabled={choice.isOff === true ? "true" : undefined}
                onClick={() => {
                  if (choice.isOff !== true) onChoose(choice);
                }}
              >
                <span className="start-agent-project-row">{choice.name}</span>{" "}
                <span className="start-agent-project-note">{choice.note}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
