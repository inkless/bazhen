import { useId } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { ListSection } from "../list/ListPage.tsx";
import { folderName } from "../search/ResultRow.tsx";
import { fileRoute } from "../task-files/folder.ts";
import { FileKind } from "../task-files/FilesSection.tsx";
import type { WrittenDay, WrittenIn } from "./days.ts";

/** How many of a row's pages are named. */
const MOST_PAGES = 3;

export type WrittenDaysProps = {
  days: readonly WrittenDay[];
  /** Only the last written is drawn, which its headings say. */
  isLately: boolean;
  /** Each row says its project, as others stand beside it. */
  isNamed: boolean;
};

/** Each task and folder under the last day it was written in, with what was written that day. */
export function WrittenDays({ days, isLately, isNamed }: WrittenDaysProps) {
  const id = useId();
  return days.map(({ day, name, count, rows }) => (
    <ListSection
      key={day}
      id={`${id}${day}`}
      title={isLately ? `Written ${name.endsWith("day") ? name.toLowerCase() : name}` : name}
      aside={
        count !== null && (
          <span className="list-section-count" data-tone="neutral">
            {count.toLocaleString("en")}
          </span>
        )
      }
    >
      <ul className="task-rows">
        {rows.map((row) => (
          <li key={row.result.task?.id ?? `${row.result.project}/${row.result.below}`}>
            <WrittenRow row={row} isNamed={isNamed} />
          </li>
        ))}
      </ul>
    </ListSection>
  ));
}

const TIME = { hour: "2-digit", minute: "2-digit" } as const;

function WrittenRow({ row, isNamed }: { row: WrittenIn; isNamed: boolean }) {
  const { result, pages, others } = row;
  const { task, project, at, files } = result;
  const first = files[0];
  const to = task === null ? first && fileRoute(first) : taskRoute(task.id, task.shortId);
  const title = task?.title ?? folderName(result);
  // A project's own files are called by its name already.
  const isOwn = task === null && result.below === "" && project !== null;
  const under = [isNamed && !isOwn && (project ?? "No project"), others]
    .filter(Boolean)
    .join(" · ");
  return (
    <div className="written-row" data-numbered={task !== null && task.shortId !== null}>
      <div className="task-row">
        {task?.shortId && <span className="task-row-id">{task.shortId}</span>}
        {to === undefined ? (
          <span className="task-row-title">{title}</span>
        ) : (
          <RouteLink to={to} className="task-row-title">
            {title}
          </RouteLink>
        )}
        {under !== "" && <span className="task-row-under">{under}</span>}
        {at !== null && (
          <time className="task-row-age" dateTime={at}>
            {new Date(at).toLocaleTimeString("en-GB", TIME)}
          </time>
        )}
      </div>
      {pages.length > 0 && (
        <ul className="written-pages">
          {pages.slice(0, MOST_PAGES).map((page) => (
            <li key={page.address}>
              <RouteLink to={fileRoute(page)} className="written-page">
                <FileKind path={page.path} />
                <span>{page.says}</span>
              </RouteLink>
            </li>
          ))}
          {pages.length > MOST_PAGES && (
            <li className="written-more">{`and ${pages.length - MOST_PAGES} more`}</li>
          )}
        </ul>
      )}
    </div>
  );
}
