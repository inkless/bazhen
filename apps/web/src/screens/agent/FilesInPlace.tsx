import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { LinksTaken, RouteLink } from "../../shell/router.tsx";
import type { Route } from "../../shell/routes.ts";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import type { Folder, FolderFiles, Read } from "../../subjects/task-files.ts";
import { FileOf, type MissingFile } from "../task-files/FileOf.tsx";
import { fileRoute, ownerRoute } from "../task-files/folder.ts";
import "./agent-task.css";

/** A folder whose files open in Details, what its owner is called, and what it holds. */
export type ShownFolder = {
  readonly folder: Folder;
  readonly name: string;
  readonly files: Read<FolderFiles>;
};

export type FilesInPlaceProps = {
  folders: readonly ShownFolder[];
  now: number;
  /** What Details show while no file is open. */
  children: ReactNode;
};

/**
 * Details in which a file of `folders` opens in their place, so the terminal beside them stays; any
 * other link goes where it says.
 */
export function FilesInPlace({ folders, now, children }: FilesInPlaceProps) {
  const { open, box, take } = useFileInPlace(folders);
  const shown = open && folders.find(({ folder }) => isSame(folder, open.folder));
  return (
    <div ref={box} className="agent-with-task">
      <LinksTaken value={take}>
        {open && shown && (
          <div className="agent-file">
            <FileOf
              {...shown}
              path={open.path}
              now={now}
              Missing={NoFile}
              aside={
                open.folder.of === "task" && (
                  <LinksTaken value={NONE_TAKEN}>
                    <RouteLink to={fileRoute(open.folder, open.path)} className="task-link">
                      Open large
                    </RouteLink>
                  </LinksTaken>
                )
              }
            />
          </div>
        )}
        <div hidden={Boolean(shown)}>{children}</div>
      </LinksTaken>
    </div>
  );
}

const NONE_TAKEN = () => false;

const NoFile = ({ title, folder }: MissingFile) => (
  <EmptyState title={title}>
    <RouteLink to={ownerRoute(folder)}>{`Back to the ${folder.of}`}</RouteLink>
  </EmptyState>
);

const isSame = (a: Folder, b: Folder) => a.of === b.of && a.id === b.id;

type OpenFile = { readonly folder: Folder; readonly path: string };

/** The file `to` is the page of, if it is one's. */
function fileAt(to: Route): OpenFile | undefined {
  if (to.name === "task-file") return { folder: { of: "task", id: to.id }, path: to.path };
  if (to.name !== "agent" || to.file === undefined) return undefined;
  return { folder: { of: "agent", id: to.id }, path: to.file };
}

/**
 * The file of `folders` that is open in Details' place, and what takes a link to one, or from it
 * back to whose it is. Focus goes to the file as it opens, and back to what opened it.
 */
function useFileInPlace(folders: readonly ShownFolder[]) {
  const [open, setOpen] = useState<OpenFile | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const opener = useRef<Element | null>(null);
  const drawn = useRef<OpenFile | null>(null);
  const take = (to: Route) => {
    const file = fileAt(to);
    if (file !== undefined) {
      if (!folders.some(({ folder }) => isSame(folder, file.folder))) return false;
      if (open === null) opener.current = document.activeElement;
      setOpen(file);
      return true;
    }
    if (open === null || to.name !== open.folder.of || to.id !== open.folder.id) return false;
    setOpen(null);
    return true;
  };
  useLayoutEffect(() => {
    if (drawn.current === open || box.current === null) return;
    drawn.current = open;
    const opened = opener.current;
    const back = opened instanceof HTMLElement && opened.isConnected ? opened : null;
    const to = open === null ? (back ?? box.current.querySelector("a")) : scrollPaneIn(box.current);
    to?.focus();
  }, [open]);
  return { open, box, take };
}
