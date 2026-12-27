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
  /** What it says of the task's project, if anything. */
  project?: string | null | undefined;
  /** What the task it is a subtask of is called, if it is one. */
  partOf: string | null;
  /** Whether a line leads to it from that task's row; the row says it in words otherwise. */
  isLined: boolean;
};

/**
 * One task on the board: a link to it over the whole row, named by who holds it and what it is part
 * of too.
 */
export function TaskRow({ row, now, project, partOf, isLined }: TaskRowProps) {
  const { who, says, ended, at } = row;
  const end = ended && [ended, at !== null && ago(at, now)].filter(Boolean).join(" ");
  const under = [partOf !== null && !isLined && `Part of ${partOf}`, project, says, end].filter(
    Boolean,
  );
  return (
    <div className="task-row" data-task={row.id}>
      {row.shortId !== null && <span className="task-row-id">{row.shortId}</span>}
      <RouteLink
        to={taskRoute(row.id, row.shortId)}
        className="task-row-title"
        label={[taskName(row), who?.said ?? [], partOf === null ? [] : `part of ${partOf}`]
          .flat()
          .join(", ")}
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
