import { NewTaskTitle, ProjectRow } from "@bazhen/protocol/web";
import type { Project } from "../../shell/project.tsx";
import type { Checked } from "../rename/Rename.tsx";

/** The most characters a project's name has, once trimmed. */
const MOST_CHARS = 60;
const FITS = new RegExp(`^.{1,${MOST_CHARS}}$`, "su");
const LETTERS = /^[A-Z]{2,4}$/;

/** The project of `projects` that has `name`, in any case; not one that only agents now gone had. */
const namedIn = (projects: readonly Project[], name: string) =>
  projects.find(
    (project) =>
      (project.savedId !== undefined || (project.agents[0]?.project ?? "") !== "") &&
      project.name.toLowerCase() === name.toLowerCase(),
  );

/**
 * Reads what was typed as a new project's name, as the daemon would, or says why it can't be one.
 * A name in the list is refused in any case: the daemon knows only of the projects saved.
 */
export function checkProjectName(typed: string, projects: readonly Project[]): Checked<string> {
  const read = NewTaskTitle.safeParse(typed);
  const isAnId = ProjectRow.shape.id.safeParse(typed.trim().toLowerCase()).success;
  if (!read.success || !FITS.test(read.data) || isAnId) {
    return {
      problem: `A project's name is 1 to ${MOST_CHARS} characters, none of them invisible, and isn't an id.`,
    };
  }
  const name = read.data;
  const listed = namedIn(projects, name);
  return listed === undefined ? { name } : { problem: `${listed.name} is already in the list.` };
}

/** Why `letters` can't start a project's short IDs; null if they can. */
export const lettersProblem = (letters: string) =>
  LETTERS.test(letters) ? null : "Use 2 to 4 letters, A to Z.";
