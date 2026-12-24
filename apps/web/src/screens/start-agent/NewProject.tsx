import { NewTaskTitle, ProjectRow } from "@bazhen/protocol/web";
import type { Ref } from "react";
import type { Checked } from "../rename/Rename.tsx";
import type { ProjectChoice } from "./ProjectField.tsx";

/** The most characters a project's name has, once trimmed. */
const MOST_CHARS = 60;
const FITS = new RegExp(`^.{1,${MOST_CHARS}}$`, "su");

/**
 * Reads what was typed as a new project's name, as the daemon would, or says why it can't be one.
 * A name in the list is refused in any case: the daemon knows only of the projects saved.
 */
export function checkProjectName(
  typed: string,
  choices: readonly ProjectChoice[],
): Checked<string> {
  const read = NewTaskTitle.safeParse(typed);
  const isAnId = ProjectRow.shape.id.safeParse(typed.trim().toLowerCase()).success;
  if (!read.success || !FITS.test(read.data) || isAnId) {
    return {
      problem: `A project's name is 1 to ${MOST_CHARS} characters, none of them invisible, and isn't an id.`,
    };
  }
  const name = read.data;
  const listed = choices.find(
    (choice) =>
      (choice.saved ?? choice.project) !== undefined &&
      choice.isOff !== true &&
      choice.name.toLowerCase() === name.toLowerCase(),
  );
  return listed === undefined ? { name } : { problem: `${listed.name} is already in the list.` };
}

export interface ProjectNameFieldProps {
  readonly ref: Ref<HTMLInputElement>;
  readonly value: string;
  readonly isDisabled: boolean;
  /** Whether what was typed is wrong, and the id of the words that say why. */
  readonly wrong: {
    readonly "aria-invalid": boolean;
    readonly "aria-describedby"?: string | undefined;
  };
  readonly onChange: (value: string) => void;
  readonly onBlur: () => void;
}

/** Names a new project. It takes focus as it is drawn, which is when New project is picked. */
export const ProjectNameField = ({
  ref,
  value,
  isDisabled,
  wrong,
  onChange,
  onBlur,
}: ProjectNameFieldProps) => (
  <label className="start-agent-field">
    <span className="start-agent-label">Project name</span>
    <input
      ref={ref}
      autoFocus
      value={value}
      readOnly={isDisabled}
      {...wrong}
      autoCapitalize="off"
      autoCorrect="off"
      spellCheck={false}
      onChange={(event) => onChange(event.target.value)}
      onBlur={onBlur}
    />
  </label>
);
