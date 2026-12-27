import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { useProjects } from "../../shell/project.tsx";
import { useFleet } from "../../subjects/fleet.ts";
import { useNotebook } from "../../subjects/task-files.ts";
import { useClock } from "../live.ts";
import { useNotebookChoices } from "./choices.tsx";
import type { Picked } from "./folders.ts";
import { NotebookPage } from "./NotebookPage.tsx";

/** How often the files' ages move on. */
const TICK_MS = 30_000;

/**
 * The notebook's first page, live. It opens in the project the rest of the app is in, so it waits for
 * the projects too. `now` pins the clock its ages are counted to.
 */
export function NotebookScreen({ now }: { now?: number }) {
  const { read } = useNotebook();
  const clock = useClock(TICK_MS, now);
  const fleet = useFleet();
  const { projects, current, isRead } = useProjects();
  const choices = useNotebookChoices();
  const isWaiting = fleet.status === "loading" || (fleet.data !== undefined && !isRead);
  const startsIn: Picked =
    !isRead || current === undefined ? "all" : current.isNone ? "none" : { project: current.name };
  const known = projects.flatMap(({ name, isNone }) => (isNone ? [] : [name]));
  const page = { ...choices, known, picked: choices.picked ?? startsIn, now: clock };
  if (read.status === "reading" || isWaiting) {
    return (
      <NotebookPage {...page}>
        <Skeleton label="Loading the notebook" />
      </NotebookPage>
    );
  }
  return (
    <NotebookPage {...page} notebook={read.data}>
      {read.status === "failed" && (
        <ErrorState message={`Can't list the notebook: ${read.message}`} />
      )}
    </NotebookPage>
  );
}
