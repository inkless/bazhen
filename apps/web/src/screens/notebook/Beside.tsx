import { bringIntoSight, scrollerOf, topIn } from "@bazhen/web-ui/scroller.ts";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { WayBackButton } from "../../shell/WayBack.tsx";
import type { NotebookFolder } from "../../subjects/task-files.ts";
import { fileName } from "../page-name.ts";
import { above, folderOf, foldersTo, isIn, stepsTo } from "./steps.ts";
import { FolderRows } from "./FolderRows.tsx";
import { NotebookTree } from "./NotebookTree.tsx";
import { useTree } from "./use-tree.ts";
import "./beside.css";

/** The page that files are beside. */
export type Page = {
  /** The folder it is listed in, or that of the page before it while it isn't read. */
  folder: NotebookFolder;
  /** Its path in the notebook. */
  place: string;
  isRead: boolean;
};

export type BesideProps = Page & Stood;

/** Where the list stands: the folder it starts at, those open in it, and the page beside it. */
export type Standing = {
  readonly top: string;
  readonly open: ReadonlySet<string>;
  readonly place: string;
  /** The folder that is listed where it is one at a time. */
  readonly into: string;
};

const at = (top: string, place: string, open: Iterable<string> = []): Standing => ({
  top,
  open: new Set([...open, ...foldersTo(top, place)]),
  place,
  into: folderOf(place),
});

/** Where a list stands, and what puts it elsewhere. */
export type Stood = { stands: Standing; stand: (stands: Standing) => void };

/** The path of the folder that a list starts at of itself: what a page in `folder` belongs to. */
export const ownOf = (folder: NotebookFolder) => stepsTo(folder).at(-1)?.path ?? "";

/**
 * Where the files beside a page stand: at what the page belongs to, and then where the person put them
 * for as long as they go from page to page in there. Null until a first page is read. It outlives the
 * list, which a narrow window takes away.
 */
export function useStanding(
  page: (Pick<Page, "place" | "isRead"> & { own: string }) | undefined,
): Omit<Stood, "stands"> & { stands: Standing | null } {
  const [stands, stand] = useState<Standing | null>(null);
  if (page === undefined || page.place === stands?.place) return { stands, stand };
  const { own, place, isRead } = page;
  const isInside = stands !== null && isIn(place, stands.top);
  // What a page outside belongs to isn't known before it is read.
  if (!isInside && !isRead) return { stands, stand };
  const now = isInside ? at(stands.top, place, stands.open) : at(own, place);
  stand(now);
  return { stands: now, stand };
}

/**
 * The files beside a page, from what the page belongs to down, under the path up to all of the
 * notebook.
 */
export const Beside = (props: BesideProps) => (
  <Above {...props} at={props.stands.top}>
    <WholeTree
      key={props.stands.top}
      stands={props.stands}
      onOpenChange={(open) => props.stand({ ...props.stands, open })}
    />
  </Above>
);

/**
 * The files of `Beside` one folder at a time, where there is no room for a tree: at the page each time
 * they are drawn.
 */
export function BesideOnPhone({ now, ...page }: Page & { now: number }) {
  const { stands, stand } = useStanding({ ...page, own: ownOf(page.folder) });
  if (stands === null) return null;
  return (
    <Above {...page} stands={stands} stand={stand} at={stands.into}>
      <OneFolder
        key={stands.into}
        top={stands.top}
        into={stands.into}
        place={page.place}
        onInto={(into) => stand({ ...stands, into })}
        now={now}
      />
    </Above>
  );
}

/** The path up over the files, the folder that is listed marked where it is `at` one of its steps. */
function Above({
  folder,
  place,
  stands: { top },
  stand,
  at: listed,
  children,
}: BesideProps & { at: string; children: ReactNode }) {
  const { task } = folder;
  const startAt = (path: string) => stand({ top: path, open: new Set(), place, into: path });
  return (
    <>
      <div className="beside-head">
        <nav aria-label="Folders above">
          {stepsTo(folder).map(({ name, path }, i) => (
            <span key={path}>
              {i > 0 && <i aria-hidden="true">/</i>}
              <button
                type="button"
                aria-current={path === top && path === listed ? "true" : undefined}
                onClick={() => startAt(path)}
              >
                {name}
              </button>
            </span>
          ))}
        </nav>
        {task !== null && top === ownOf(folder) && (
          <RouteLink to={taskRoute(task.id, task.shortId ?? null)} className="task-link">
            {task.title}
          </RouteLink>
        )}
      </div>
      <div className="beside-files">{children}</div>
    </>
  );
}

export function WholeTree({
  stands: { top, open, place },
  onOpenChange,
}: {
  stands: Standing;
  onOpenChange: (open: ReadonlySet<string>) => void;
}) {
  const tree = useTree({ top: { at: top }, open, place });
  return (
    <NotebookTree tree={tree} label="Files" place={place} open={open} onOpenChange={onOpenChange} />
  );
}

const NONE_OPEN: ReadonlySet<string> = new Set();

type OneFolderProps = {
  /** The folder the list starts at. */
  top: string;
  /** The folder that is listed. */
  into: string;
  /** The page that is open, by its path in the notebook. */
  place?: string;
  onInto: (path: string) => void;
  now: number;
};

/** One folder of the list, the page's own at first, with the way out of it up to where the list starts. */
export function OneFolder({ top, into: path, place, onInto, now }: OneFolderProps) {
  const tree = useTree({ top: { at: path }, open: NONE_OPEN, place, now });
  const up = above(path);
  const box = useRef<HTMLDivElement>(null);
  const { isRead } = tree;
  useLayoutEffect(() => {
    const row = isRead ? box.current?.querySelector(".folder-row[aria-current]") : null;
    const pane = row && scrollerOf(row);
    if (pane) bringIntoSight(pane, topIn(pane, row), row.clientHeight);
  }, [isRead]);
  const own = tree.own !== undefined && "data" in tree.own ? tree.own.data : undefined;
  const called = own?.task?.shortId ?? own?.project ?? fileName(path);
  return (
    <>
      {path !== top && (
        <div className="beside-into">
          <WayBackButton onPress={() => onInto(isIn(up, top) ? up : top)}>
            {up === "" ? "Notebook" : fileName(up)}
          </WayBackButton>
          <h2>{called}</h2>
        </div>
      )}
      <div ref={box}>
        <FolderRows tree={tree} onInto={onInto} place={place} />
      </div>
    </>
  );
}
