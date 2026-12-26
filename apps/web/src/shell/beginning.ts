import { createContext, use } from "react";
import { useFleet } from "../subjects/fleet.ts";
import { useProjectRows } from "../subjects/projects.ts";
import { SHELLS_SHOWN, useShells } from "../subjects/shells.ts";
import { useProjects } from "./project.tsx";

/** Where the person stands with Bazhen, for the screen that welcomes them. */
export interface Beginning {
  /** Whether there is no project, live agent or open shell; undefined until all are read. */
  readonly isEmpty: boolean | undefined;
  /** Opens the dialog that starts an agent; null where there is none. */
  readonly startAgent: (() => void) | null;
}

/** Given by the shell to the screens in it. */
export const BeginningContext = createContext<Beginning>({ isEmpty: false, startAgent: null });

export const useBeginning = (): Beginning => use(BeginningContext);

/**
 * Whether there is no project, live agent or open shell; undefined until all are read. An ended
 * agent doesn't count: a first start that fails leaves one. Nor does the shell `closed`, which the
 * list may still have for a moment.
 */
export function useIsEmpty(closed?: string): boolean | undefined {
  const fleet = useFleet();
  const rows = useProjectRows();
  const shells = useShells(SHELLS_SHOWN);
  // Has one just made before the daemon lists it.
  const { projects } = useProjects();
  if (fleet.status === "loading" || rows.status === "loading" || shells.status === "loading") {
    return undefined;
  }
  const gone = shells.data?.shells.filter(({ id }) => id === closed).length;
  return (
    fleet.data?.liveCount === 0 &&
    shells.data?.shellCount === gone &&
    rows.data?.every(({ name }) => name === "") === true &&
    projects.every(({ isNone }) => isNone)
  );
}
