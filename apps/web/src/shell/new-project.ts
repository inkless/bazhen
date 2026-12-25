import { createContext, use } from "react";

/** What the form of a new project has in it as it opens. */
export interface ProjectStart {
  /** One that agents already run under, which the form then takes though the list has it. */
  readonly name: string;
  readonly folder?: string | undefined;
}

export type OpenNewProject = (start?: ProjectStart) => void;

/** Given by the shell, to the screens in it, where it has the form. */
export const NewProjectContext = createContext<OpenNewProject | null>(null);

/** Opens the form that makes a project, for a screen; null where there is none. */
export const useNewProject = (): OpenNewProject | null => use(NewProjectContext);
