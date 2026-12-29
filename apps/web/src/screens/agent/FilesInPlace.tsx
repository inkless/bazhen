import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { type ReactNode, useLayoutEffect, useRef } from "react";
import {
  dropFile,
  type Going,
  LinksTaken,
  navigateWithin,
  RouteLink,
  useCameFrom,
  useRecalled,
  useRoute,
} from "../../shell/router.tsx";
import type { Route, RouteOf } from "../../shell/routes.ts";
import { scrollPaneIn } from "../../shell/ScrollPane.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { WayBack } from "../../shell/WayBack.tsx";
import { type Folder, type FolderFiles, type Read, placeOf } from "../../subjects/task-files.ts";
import { inTerminal } from "../../terminal/focus.ts";
import { fileName } from "../page-name.ts";
import { NOT_LISTED, OpenFile, unlisted } from "../task-files/FileOf.tsx";
import "./agent-task.css";

/** A folder whose files open in Details, what its owner is called, and what it holds. */
export type ShownFolder = {
  readonly folder: Folder;
  readonly name: string;
  readonly files: Read<FolderFiles>;
};

export type FilesInPlaceProps = {
  /** The agent whose Details they are, at whose address a file opens. */
  agentId: string;
  folders: readonly ShownFolder[];
  /** The window's. */
  size: SizeClass;
  now: number;
  /** What Details show while no file is open. */
  children: ReactNode;
};

/**
 * Details in which a file of `folders` opens in their place, so the terminal beside them stays; any
 * other link goes where it says. The page's address names the one that is open.
 */
export function FilesInPlace({ agentId, folders, size, now, children }: FilesInPlaceProps) {
  const route = useRoute();
  const path = route?.name === "agent" && route.id === agentId ? route.file : undefined;
  const found = path === undefined ? undefined : fileAt(path, folders);
  const agent: RouteOf<"agent"> = { name: "agent", id: agentId };
  const from = useCameFrom();
  /** The file whose link opened this one, which is behind it. */
  const opener = from?.name === "agent" && from.id === agentId ? from.file : undefined;
  const isRecalled = useRecalled();
  useGoneDropped({
    agentId,
    recalled: isRecalled ? path : undefined,
    // Not where only what was listed before they left has it: it may be gone since.
    isFound: found !== undefined && found.files.status !== "reading",
    areListed: folders.every(({ files }) => files.status === "ready"),
  });
  const { box, openerRef } = useFocusMoved(path, { isDrawn: found !== undefined, isRecalled });
  const take = (to: Route, going: Going) => {
    if (to.name === "notebook-file" && fileAt(to.path, folders) !== undefined) {
      if (path === undefined) openerRef.current = document.activeElement;
      navigateWithin({ ...agent, file: to.path }, going);
      return true;
    }
    if (path === undefined || to.name !== "agent" || to.id !== agentId) return false;
    navigateWithin(to, going);
    return true;
  };
  return (
    <div ref={box} className="agent-with-task">
      <LinksTaken value={take}>
        {path !== undefined && (
          <div className="agent-file">
            {found === undefined ? (
              <NoFile agent={agent} path={path} folders={folders} />
            ) : (
              <OpenFile
                list={found.list}
                file={found.file}
                problem={unlisted(found.folder, found.files)}
                name={found.name}
                size={size}
                now={now}
                back={
                  opener === undefined ? (
                    <WayBack to={agent}>Back</WayBack>
                  ) : (
                    <WayBack to={{ ...agent, file: opener }}>
                      <span className="visually-hidden">Back to </span>
                      {fileName(opener)}
                    </WayBack>
                  )
                }
                aside={<InNotebook path={path}>Open in the notebook</InNotebook>}
              />
            )}
          </div>
        )}
        <div hidden={path !== undefined}>{children}</div>
      </LinksTaken>
    </div>
  );
}

const NONE_TAKEN = () => false;

/** Leads to the page the file at `path` has in the notebook. */
const InNotebook = ({ path, children }: { path: string; children: string }) => (
  <LinksTaken value={NONE_TAKEN}>
    <RouteLink to={{ name: "notebook-file", path }} className="task-link">
      {children}
    </RouteLink>
  </LinksTaken>
);

type NoFileProps = {
  agent: Route;
  path: string;
  folders: readonly ShownFolder[];
};

/** In the file's place while the lists that may name it are read, or once none of them does. */
function NoFile({ agent, path, folders }: NoFileProps) {
  if (folders.some(({ files }) => files.status === "reading")) {
    return <Skeleton label="Loading the file" />;
  }
  const problems = folders.flatMap(({ folder, files }) => unlisted(folder, files) ?? []);
  const isCut = folders.some(({ files }) => "data" in files && files.data?.more);
  return (
    <>
      {problems.map((problem) => (
        <ErrorState key={problem} message={problem} />
      ))}
      <EmptyState title={isCut ? NOT_LISTED : "This agent has no such file now."}>
        <RouteLink to={agent} going="back" className="task-link">
          Back to the agent
        </RouteLink>
        <InNotebook path={path}>Look in the notebook</InNotebook>
      </EmptyState>
    </>
  );
}

/** The file at `path` of the notebook and the one of `folders` it is in, if it is in one. */
function fileAt(path: string, folders: readonly ShownFolder[]) {
  for (const shown of folders) {
    const list = "data" in shown.files ? shown.files.data : undefined;
    const file = list?.files.find((one) => placeOf(one) === path);
    if (list !== undefined && file !== undefined) return { ...shown, list, file };
  }
  return undefined;
}

type Recalled = {
  agentId: string;
  /** The path of the open file where it is there because it was the last time. */
  recalled: string | undefined;
  isFound: boolean;
  areListed: boolean;
};

/**
 * Leads to Details themselves in place of a recalled file that was gone by the time the person came
 * back. One that goes later, as they have it open, is said to be.
 */
function useGoneDropped({ agentId, recalled, isFound, areListed }: Recalled) {
  const seen = useRef<string | undefined>(undefined);
  useLayoutEffect(() => {
    if (recalled === undefined) return;
    if (isFound) seen.current = recalled;
    else if (areListed && seen.current !== recalled) dropFile(agentId);
  }, [agentId, recalled, isFound, areListed]);
}

/**
 * Focus goes to the file at `path` once it `isDrawn`, and back to its `opener` as it closes, unless
 * the person is elsewhere by then: typing in the terminal, or gone to it. A file that `isRecalled`
 * as they come to the agent takes none, as that goes to its terminal.
 */
function useFocusMoved(
  path: string | undefined,
  { isDrawn, isRecalled }: { isDrawn: boolean; isRecalled: boolean },
) {
  const box = useRef<HTMLDivElement>(null);
  const openerRef = useRef<Element | null>(null);
  const moved = useRef<string | undefined>(undefined);
  useLayoutEffect(() => {
    if (moved.current === path || box.current === null) return;
    const held = document.activeElement;
    if (path !== undefined) {
      if (!isDrawn) return;
      const isComing = isRecalled && moved.current === undefined;
      moved.current = path;
      if (!isComing && !inTerminal(held)) scrollPaneIn(box.current)?.focus();
      return;
    }
    moved.current = path;
    if (held !== null && held !== document.body && !box.current.contains(held)) return;
    const { current: opened } = openerRef;
    const back = opened instanceof HTMLElement && opened.isConnected ? opened : null;
    (back ?? box.current.querySelector("a"))?.focus();
  }, [path, isDrawn, isRecalled]);
  return { box, openerRef };
}
