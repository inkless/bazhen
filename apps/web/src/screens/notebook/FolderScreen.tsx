import { type MouseEvent, useLayoutEffect, useRef } from "react";
import { PageHead } from "../../shell/PageHead.tsx";
import { PageLink, PageMessage } from "../../shell/PageMessage.tsx";
import { RouteLink, useCameFrom } from "../../shell/router.tsx";
import { type Route, taskRoute } from "../../shell/routes.ts";
import { ScrollPane, scrollPaneIn } from "../../shell/ScrollPane.tsx";
import { WayBack } from "../../shell/WayBack.tsx";
import { isMissing } from "../agent/agent.ts";
import { useClock } from "../live.ts";
import { fileName, useNameOf } from "../page-name.ts";
import { useNotebookChoices } from "./choices.tsx";
import { FolderRows } from "./FolderRows.tsx";
import { folderId } from "./tree.ts";
import { useTree } from "./use-tree.ts";
import "../list/list-page.css";

/** How often the files' ages move on. */
const TICK_MS = 30_000;

const NONE_OPEN: ReadonlySet<string> = new Set();

/** What leads up from the folder at `path`: the one it is in, or the first page, where projects stand. */
function above(path: string): Route {
  const up = path.slice(0, Math.max(0, path.lastIndexOf("/")));
  if (up === "" || up === "projects") return { name: "notebook" };
  return { name: "notebook-folder", path: up };
}

/** One folder of the notebook as a page: what is directly in it, each folder leading to its own. */
export function FolderScreen({ path, now }: { path: string; now?: number }) {
  const clock = useClock(TICK_MS, now);
  const tree = useTree({ top: { at: path }, open: NONE_OPEN, now: clock });
  const { own, isRead } = tree;
  const from = useCameFrom();
  const to = from ?? above(path);
  const back = useNameOf(to);
  const page = useRef<HTMLElement>(null);
  const { leaveAt, backAt } = useNotebookChoices();
  useLayoutEffect(() => {
    const top = isRead ? backAt(folderId(path)) : null;
    if (top !== null && page.current !== null) scrollPaneIn(page.current)?.scrollTo(0, top);
  }, [isRead, path, backAt]);
  if (own?.status === "failed" && isMissing(own.code ?? null)) {
    return (
      <PageMessage title="There's no such folder in the notebook.">
        <PageLink to={to} going="back">
          {back === null ? "Back" : `Back to ${back}`}
        </PageLink>
      </PageMessage>
    );
  }
  const { task = null, project = null } = (own && "data" in own && own.data) || {};
  const title =
    task === null
      ? (project ?? fileName(path))
      : [task.shortId, task.title].filter(Boolean).join(" ");
  const onLeft = ({ target, currentTarget }: MouseEvent<HTMLElement>) => {
    if (!(target instanceof Element) || target.closest("a.folder-row") === null) return;
    leaveAt(folderId(path), scrollPaneIn(currentTarget)?.scrollTop ?? 0);
  };
  return (
    <section ref={page} className="list-page" aria-label={title} onClickCapture={onLeft}>
      <PageHead
        title={title}
        back={
          <WayBack to={to}>
            {back === null ? (
              "Back"
            ) : (
              <>
                <span className="visually-hidden">Back to </span>
                {back}
              </>
            )}
          </WayBack>
        }
      >
        {task !== null && (
          <RouteLink to={taskRoute(task.id, task.shortId ?? null)} className="task-link">
            Go to the task
          </RouteLink>
        )}
      </PageHead>
      <ScrollPane label="What is in the folder">
        <div className="list-page-body">
          <FolderRows tree={tree} />
        </div>
      </ScrollPane>
    </section>
  );
}
