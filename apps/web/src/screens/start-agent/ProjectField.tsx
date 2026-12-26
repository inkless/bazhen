import { Button } from "@bazhen/web-ui/Button.tsx";
import { Icon } from "@bazhen/web-ui/Icon.tsx";
import { type KeyboardEvent, useId, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { type Project, projectName } from "../../shell/project.tsx";

/** What choosing `project` means: a folder to give, or the agents it has. */
function noteOf({ isNone, agents }: Project): string {
  if (isNone) return "Pick a directory";
  if (agents.length === 0) return "No agents running";
  return `${agents.length} agent${agents.length === 1 ? "" : "s"}`;
}

export interface ProjectFieldProps {
  /** The projects and No project, in the person's order. */
  readonly choices: readonly Project[];
  /** What is chosen; undefined where none could be read. */
  readonly current: Project | undefined;
  readonly isDisabled: boolean;
  readonly onChoose: (choice: Project) => void;
}

/** A button that says the project chosen, and opens the list to choose another under it. */
export function ProjectField(props: ProjectFieldProps) {
  const { choices, current, isDisabled, onChoose } = props;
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
        isDisabled={isDisabled}
        onPress={() => setOpen(!isOpen)}
      >
        <span className="visually-hidden">Project: </span>
        <span className="start-agent-project-name">{current?.name ?? projectName("")}</span>
        <Icon name="chevron-down" size="sm" />
      </Button>
      {isOpen && !isDisabled && (
        <ProjectList
          id={id}
          choices={choices}
          current={current}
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

interface ProjectListProps extends Pick<ProjectFieldProps, "choices" | "current" | "onChoose"> {
  readonly id: string;
  readonly onClose: () => void;
}

/** Drawn only while it is open, so each opening starts with no filter. */
function ProjectList({ id, choices, current, onChoose, onClose }: ProjectListProps) {
  const [filter, setFilter] = useState("");
  const wanted = filter.trim().toLowerCase();
  const found = choices.filter(({ name }) => name.toLowerCase().includes(wanted));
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
    const [first] = found;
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
                <span className="start-agent-project-row">{choice.name}</span>{" "}
                <span className="start-agent-project-note">{noteOf(choice)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
