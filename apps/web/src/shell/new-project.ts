import { createContext, use } from "react";

/** Given by the shell, to the screens in it, where it has the form. */
export const NewProjectContext = createContext<(() => void) | null>(null);

/** Opens the form that makes a project, for a screen; null where there is none. */
export const useNewProject = (): (() => void) | null => use(NewProjectContext);
