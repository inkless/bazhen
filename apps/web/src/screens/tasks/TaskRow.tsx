import { Lamp } from "@bazhen/web-ui/Lamp.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { since } from "../fleet/line.ts";
import type { BoardRow } from "./sections.ts";

export type TaskRowProps = {
  row: BoardRow;
  /** The clock its age is counted to. */
  now: number;
  /** Names the task's project, on a board of more than one. */
  withProject?: boolean;
};

/**
 * One task on the board. A held one is a link to the agent it leads with, named by the task, the
 * agents and the state, and ends in a link to the task; any other is a link to the task. The first
 * stretches over the whole row.
 */
export function TaskRow({ row, now, withProject = false }: TaskRowProps) {
  const { lead, who, says } = row;
  const under = [withProject ? row.project : null, says].filter((part) => part !== null);
  return (
    <div className="task-row" data-task={row.id}>
      {lead === null ? (
        <RouteLink to={{ name: "task", id: row.id }} className="task-row-title">
          {row.title}
        </RouteLink>
      ) : (
        <RouteLink
          to={{ name: "agent", id: lead.agentId }}
          className="task-row-title"
          label={`${row.title}, ${who ?? ""}, ${lead.word}`}
        >
          {row.title}
        </RouteLink>
      )}
      <span className="task-row-under">
        {who !== null && (
          <span className="task-row-who">
            {lead !== null && <Lamp state={lead.lamp} />}
            {who}
          </span>
        )}
        {under.length > 0 && <span className="task-row-says">{under.join(" · ")}</span>}
      </span>
      {row.at !== null && <span className="task-row-age">{since(row.at, now)}</span>}
      {lead !== null && (
        <RouteLink
          to={{ name: "task", id: row.id }}
          className="task-link task-row-open"
          label={`Open task ${row.title}`}
        >
          Open task
        </RouteLink>
      )}
    </div>
  );
}
