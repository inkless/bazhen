import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { taskName } from "../../subjects/tasks.ts";
import { ago, since } from "../fleet/line.ts";
import type { BoardRow } from "./sections.ts";

export type TaskRowProps = {
  row: BoardRow;
  /** The clock its age is counted to. */
  now: number;
  /** Names the task's project, on a board of more than one. */
  withProject?: boolean;
};

/** One task on the board: a link to it over the whole row, named by who holds it too. */
export function TaskRow({ row, now, withProject = false }: TaskRowProps) {
  const { who, says, ended, at } = row;
  const end = ended && [ended, at !== null && ago(at, now)].filter(Boolean).join(" ");
  const under = [withProject && row.project, says, end].filter(Boolean);
  return (
    <div className="task-row" data-task={row.id}>
      {row.shortId !== null && <span className="task-row-id">{row.shortId}</span>}
      <RouteLink
        to={taskRoute(row.id, row.shortId)}
        className="task-row-title"
        label={[taskName(row), who?.said ?? []].flat().join(", ")}
      >
        {row.title}
      </RouteLink>
      <span className="task-row-under">
        {who !== null && <span className="task-row-who">{who.drawn}</span>}
        {under.length > 0 && <span className="task-row-says">{under.join(" · ")}</span>}
      </span>
      {at !== null && !ended && <span className="task-row-age">{since(at, now)}</span>}
    </div>
  );
}
