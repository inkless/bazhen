import { StatusChip } from "@bazhen/web-ui/StatusChip.tsx";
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
        <LinkChips row={row} />
        {under.length > 0 && <span className="task-row-says">{under.join(" · ")}</span>}
      </span>
      {at !== null && !ended && <span className="task-row-age">{since(at, now)}</span>}
    </div>
  );
}

/** The first of a task's links, each with the first of its labels, and how many more there are. */
function LinkChips({ row: { links, linkCount } }: { row: BoardRow }) {
  const more = linkCount - links.length;
  return (
    <>
      {links.map(({ name, label }, i) => (
        <StatusChip
          key={i}
          tone={label?.tone ?? "neutral"}
          label={label === null ? name : `${name} · ${label.text}`}
        />
      ))}
      {more > 0 && <span>{`and ${more} more ${more === 1 ? "link" : "links"}`}</span>}
    </>
  );
}
