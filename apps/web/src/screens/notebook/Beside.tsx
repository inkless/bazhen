import { useState } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { WayBackButton } from "../../shell/WayBack.tsx";
import type { NotebookFolder } from "../../subjects/task-files.ts";
import { fileName } from "../page-name.ts";
import { folderOf, foldersTo, isIn, stepsTo } from "./steps.ts";
import { FolderRows } from "./FolderRows.tsx";
import { NotebookTree } from "./NotebookTree.tsx";
import { useTree } from "./use-tree.ts";
import "./beside.css";

export type BesideProps = {
  /** The folder the open page is listed in. */
  folder: NotebookFolder;
  /** The open page, by its path in the notebook. */
  place: string;
  now: number;
  /** One folder at a time, where there is no room for a tree. */
  isPhone?: boolean;
};

/** Where the list stands: the folder it starts at, those open in it, and the page beside it. */
type Standing = {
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

/**
 * The files beside a page, from what the page belongs to down, under the path up to all of the
 * notebook. It stays where the person put it while they go from page to page in it.
 */
export function Beside({ folder, place, now, isPhone = false }: BesideProps) {
  const steps = stepsTo(folder);
  const own = steps.at(-1)?.path ?? "";
  const [stands, setStands] = useState(() => at(own, place));
  let shown = stands;
  if (stands.place !== place) {
    shown = isIn(place, stands.top) ? at(stands.top, place, stands.open) : at(own, place);
    setStands(shown);
  }
  const { top, into } = shown;
  const { task } = folder;
  const startAt = (path: string) => setStands({ top: path, open: new Set(), place, into: path });
  const isListed = !isPhone || into === top;
  return (
    <>
      <div className="beside-head">
        <nav aria-label="Folders above">
          {steps.map(({ name, path }, i) => (
            <span key={path}>
              {i > 0 && <i aria-hidden="true">/</i>}
              <button
                type="button"
                aria-current={path === top && isListed ? "true" : undefined}
                onClick={() => startAt(path)}
              >
                {name}
              </button>
            </span>
          ))}
        </nav>
        {task !== null && top === own && (
          <RouteLink to={taskRoute(task.id, task.shortId ?? null)} className="task-link">
            {task.title}
          </RouteLink>
        )}
      </div>
      <div className="beside-files">
        {isPhone ? (
          <OneFolder
            key={into}
            stands={shown}
            onInto={(path) => setStands({ ...shown, into: path })}
            now={now}
          />
        ) : (
          <WholeTree
            key={top}
            stands={shown}
            onOpenChange={(open) => setStands({ ...shown, open })}
          />
        )}
      </div>
    </>
  );
}

function WholeTree({
  stands: { top, open, place },
  onOpenChange,
}: {
  stands: Standing;
  onOpenChange: (open: ReadonlySet<string>) => void;
}) {
  const tree = useTree({ top: { at: top }, open, place });
  return <NotebookTree tree={tree} label="Files" open={open} onOpenChange={onOpenChange} />;
}

const NONE_OPEN: ReadonlySet<string> = new Set();

type OneFolderProps = { stands: Standing; onInto: (path: string) => void; now: number };

/** One folder of the list, the page's own at first, with the way out of it up to where the list starts. */
function OneFolder({ stands: { top, place, into: path }, onInto, now }: OneFolderProps) {
  const tree = useTree({ top: { at: path }, open: NONE_OPEN, place, now });
  const up = folderOf(path);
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
      <FolderRows tree={tree} onInto={onInto} />
    </>
  );
}
