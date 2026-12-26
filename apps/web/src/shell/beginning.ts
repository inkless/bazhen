import { createContext, use } from "react";
import { useFleet } from "../subjects/fleet.ts";
import { useProjectRows } from "../subjects/projects.ts";
import { useProjects } from "./project.tsx";

/** Where the person stands with Bazhen, for the screen that welcomes them. */
export interface Beginning {
  /** Whether there is no project and no live agent; undefined until both are read. */
  readonly isEmpty: boolean | undefined;
  /** Opens the dialog that starts an agent; null where there is none. */
  readonly startAgent: (() => void) | null;
}

/** Given by the shell to the screens in it. */
export const BeginningContext = createContext<Beginning>({ isEmpty: false, startAgent: null });

export const useBeginning = (): Beginning => use(BeginningContext);

/**
 * Whether there is no project and no live agent; undefined until both are read. An ended agent
 * doesn't count: a first start that fails leaves one.
 */
export function useIsEmpty(): boolean | undefined {
  const fleet = useFleet();
  const rows = useProjectRows();
  // Has one just made before the daemon lists it.
  const { projects } = useProjects();
  if (fleet.status === "loading" || rows.status === "loading") return undefined;
  return (
    fleet.data?.liveCount === 0 &&
    rows.data?.every(({ name }) => name === "") === true &&
    projects.every(({ isNone }) => isNone)
  );
}
