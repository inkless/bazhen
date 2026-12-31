import { IconButton } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { Tooltip } from "@bazhen/web-ui/Tooltip.tsx";
import { type ReactNode, useLayoutEffect, useMemo, useRef } from "react";
import { usePinFile } from "../../shell/pin-file.ts";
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
import {
  type Folder,
  type FolderFile,
  type FolderFiles,
  type Read,
  placeOf,
  useNotebookFile,
} from "../../subjects/task-files.ts";
import { usePageLayout } from "../../subjects/page-layout.ts";
import { inTerminal } from "../../terminal/focus.ts";
import { fileName } from "../page-name.ts";
import { isMissing } from "./agent.ts";
import { useStanding } from "../notebook/Beside.tsx";
import { InFolder } from "../notebook/InFolder.tsx";
import { isIn } from "../notebook/steps.ts";
import { NOT_LISTED, OpenFile, unlisted } from "../task-files/FileOf.tsx";
import "./agent-task.css";

/** A folder whose files open in Details, what its owner is called, and what it holds. */
export type ShownFolder = {
  readonly folder: Folder;
  readonly name: string;
  readonly files: Read<FolderFiles>;
  /** Reads it again, as once a file of it was pinned. */
  readonly readAgain: () => void;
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

/** The path of the file open in the Details of the agent of `agentId`, which has all their room. */
export function useOpenFile(agentId: string): string | undefined {
  const route = useRoute();
  return route?.name === "agent" && route.id === agentId ? route.file : undefined;
}

/**
 * Details in which a file of `folders` opens in their place, so the terminal beside them stays; any
 * other link goes where it says. The page's address names the one that is open.
 */
export function FilesInPlace({ agentId, folders, size, now, children }: FilesInPlaceProps) {
  const path = useOpenFile(agentId);
  const { found, isLookedFor, isGone } = useFileAt(path, folders);
  const { stands, stand } = useStanding(
    found && { own: topOf(found.file), place: placeOf(found.file), isRead: true },
  );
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
    areListed: !isLookedFor && folders.every(({ files }) => files.status === "ready"),
  });
  const { box, openerRef } = useFocusMoved(path, { isDrawn: found !== undefined, isRecalled });
  const take = (to: Route, going: Going) => {
    if (to.name === "notebook-file" && folderAt(to.path, folders) !== undefined) {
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
              <NoFile
                agent={agent}
                path={path}
                folders={folders}
                isLookedFor={isLookedFor}
                isGone={isGone}
              />
            ) : (
              <OpenFile
                list={found.list}
                file={found.file}
                problem={unlisted(found.folder, found.files)}
                name={found.name}
                beside={{
                  page: null,
                  over: stands && <InFolder size={size} now={now} stands={stands} stand={stand} />,
                }}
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
                toAnswer={<AnswerIt path={path} />}
                tools={
                  found.isPinned !== undefined && (
                    <PinFile
                      file={found.file}
                      isPinned={found.isPinned}
                      readAgain={found.readAgain}
                    />
                  )
                }
              />
            )}
          </div>
        )}
        <div hidden={path !== undefined}>{children}</div>
      </LinksTaken>
    </div>
  );
}

type PinFileProps = { file: FolderFile; isPinned: boolean; readAgain: () => void };

/** Pins the open file, or unpins it: its icon alone, for the room, filled where it is pinned. */
function PinFile({ file, isPinned, readAgain }: PinFileProps) {
  const pin = usePinFile(readAgain);
  return (
    <span className="pin-file">
      <Tooltip text={isPinned ? "Unpin" : "Pin"} placement="bottom">
        <IconButton
          icon="pin"
          variant="secondary"
          aria-label={`Pin ${fileName(file.path)}`}
          aria-pressed={isPinned}
          onPress={() => pin(file, !isPinned)}
        />
      </Tooltip>
    </span>
  );
}

const NONE_TAKEN = () => false;

type InNotebookProps = {
  path: string;
  /** Has first call on a plain click, as for `LinksTaken`; not Details, which would open it here. */
  isTaken?: () => boolean;
  children: string;
};

/** Leads to the page the file at `path` has in the notebook. */
const InNotebook = ({ path, isTaken = NONE_TAKEN, children }: InNotebookProps) => (
  <LinksTaken value={isTaken}>
    <RouteLink to={{ name: "notebook-file", path }} className="task-link">
      {children}
    </RouteLink>
  </LinksTaken>
);

/** Leads there with the answers shown, from a page that asks to decide something. */
function AnswerIt({ path }: { path: string }) {
  const { showAnswers } = usePageLayout();
  const isTaken = () => {
    showAnswers(true);
    return false;
  };
  return (
    <InNotebook path={path} isTaken={isTaken}>
      Answer in the notebook
    </InNotebook>
  );
}

type NoFileProps = {
  agent: Route;
  path: string;
  folders: readonly ShownFolder[];
  /** Whether it is asked for by itself, as no list has it. */
  isLookedFor: boolean;
  /** Whether it was, and isn't there. */
  isGone: boolean;
};

/** In the file's place while what may name it is read, or once nothing does. */
function NoFile({ agent, path, folders, isLookedFor, isGone }: NoFileProps) {
  if (isLookedFor || folders.some(({ files }) => files.status === "reading")) {
    return <Skeleton label="Loading the file" />;
  }
  const problems = folders.flatMap(({ folder, files }) => unlisted(folder, files) ?? []);
  const isCut = !isGone && folders.some(({ files }) => "data" in files && files.data?.more);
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

/** The path in the notebook of the folder that `file` is listed in. */
const topOf = (file: FolderFile) => placeOf(file).slice(0, -(file.path.length + 1));

const listOf = ({ files }: ShownFolder) => ("data" in files ? files.data : undefined);

/** The one of `folders` that lists the file at `path` of the notebook, or else that it would be in. */
function folderAt(path: string, folders: readonly ShownFolder[]) {
  const isListed = (shown: ShownFolder) =>
    listOf(shown)?.files.some((one) => placeOf(one) === path);
  const holds = (shown: ShownFolder) => {
    const first = listOf(shown)?.files[0];
    return first !== undefined && isIn(path, topOf(first));
  };
  return folders.find(isListed) ?? folders.find(holds);
}

/**
 * The file at `path` of the notebook, and the one of `folders` it is in, if it is in one. A list ends
 * at so many files and is a while old, so a file it doesn't name is asked for by itself.
 */
function useFileAt(path: string | undefined, folders: readonly ShownFolder[]) {
  const shown = path === undefined ? undefined : folderAt(path, folders);
  const list = shown && listOf(shown);
  const listed = list?.files.find((one) => placeOf(one) === path);
  const isAsked = shown !== undefined && listed === undefined;
  const read = useNotebookFile(path ?? "", isAsked);
  const answer = isAsked && "data" in read ? read.data : undefined;
  const asked = useMemo(() => {
    const file = answer?.folder.files.find(({ address }) => address === answer.address);
    if (list === undefined || file === undefined) return undefined;
    return { file, list: { files: [...list.files, file], more: true } };
  }, [answer, list]);
  const inList = list && listed && { file: listed, list };
  const at = inList ?? asked;
  /** Undefined where no list names the file, as the list is what says so. */
  const isPinned = inList && (inList.list.pinned ?? []).includes(inList.file.address);
  return {
    found: shown && at && { ...shown, ...at, isPinned },
    isLookedFor: isAsked && read.status === "reading",
    isGone: isAsked && read.status === "failed" && isMissing(read.code ?? null),
  };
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
