import { type ReactNode, useId, useLayoutEffect, useRef, useState } from "react";
import { RouteLink, useGoTo } from "../../shell/router.tsx";
import type { SizeClass } from "../../shell/Shell.tsx";
import { WayBackButton } from "../../shell/WayBack.tsx";
import type { Folder, FolderFile, FolderFiles, Read } from "../../subjects/task-files.ts";
import { since } from "../fleet/line.ts";
import { fileName } from "../page-name.ts";
import { FolderRows } from "../notebook/FolderRows.tsx";
import { NotebookTree } from "../notebook/NotebookTree.tsx";
import { above, isIn } from "../notebook/steps.ts";
import { useTree } from "../notebook/use-tree.ts";
import { PinMark } from "../PinMark.tsx";
import { PageSection, type PageSectionProps } from "../tasks/PageSection.tsx";
import { kindOf, sizeOf } from "./files.ts";
import { fileRoute, topOf } from "./folder.ts";
import "../notebook/beside.css";
import "./files.css";

export type FilesSectionProps = {
  read: Read<FolderFiles>;
  /** The window's: a compact one goes into a folder at a time. */
  size: SizeClass;
  now: number;
  /** The person asked for the page at its files, so it goes there once they are drawn. */
  isSought?: boolean;
};

const NONE_OPEN: ReadonlySet<string> = new Set();

/** The files in a task's folder as a tree, folders closed until opened; nothing where there are none. */
export function FilesSection({ read, size, now, isSought = false }: FilesSectionProps) {
  const section = useRef<HTMLElement>(null);
  const { files, more = false } = ("data" in read && read.data) || {};
  const isNone = files !== undefined && files.length === 0 && !more && read.status === "ready";
  const isDrawn = read.status !== "reading" && !isNone;
  useLayoutEffect(() => {
    if (!isSought || !isDrawn) return;
    section.current?.focus({ preventScroll: true });
    section.current?.scrollIntoView();
  }, [isSought, isDrawn]);
  if (!isDrawn) return null;
  const first = files?.[0];
  const top = first === undefined ? undefined : topOf(first);
  return (
    <PageSection title="Files" count={more ? undefined : files?.length} ref={section}>
      {read.status === "failed" && <p>{`Couldn't list the task's files: ${read.message}`}</p>}
      {top !== undefined ? (
        <FilesTree key={top} top={top} size={size} now={now} />
      ) : (
        more && <p>{MORE}</p>
      )}
    </PageSection>
  );
}

type FilesTreeProps = { top: string; size: SizeClass; now: number };

/** One folder of the task's files at a time on a phone, and the whole tree where there is room. */
function FilesTree({ top, size, now }: FilesTreeProps) {
  const isCompact = size === "compact";
  const [open, setOpen] = useState<ReadonlySet<string>>(() => new Set());
  const [into, setInto] = useState(top);
  const at = isCompact ? into : top;
  const tree = useTree({ top: { at }, open: isCompact ? NONE_OPEN : open, now });
  if (!isCompact) {
    return (
      <div className="task-files-tree">
        <NotebookTree tree={tree} label="Files" open={open} onOpenChange={setOpen} />
      </div>
    );
  }
  return <CompactFolder top={top} into={into} onInto={setInto} tree={tree} />;
}

type CompactFolderProps = {
  top: string;
  into: string;
  onInto: (path: string) => void;
  tree: ReturnType<typeof useTree>;
};

/** A folder gone into on a phone, with the way back up to the task's folder. */
function CompactFolder({ top, into, onInto, tree }: CompactFolderProps) {
  const up = above(into);
  return (
    <>
      {into !== top && (
        <div className="beside-into">
          <WayBackButton onPress={() => onInto(isIn(up, top) ? up : top)}>
            {fileName(up)}
          </WayBackButton>
          <h2>{fileName(into)}</h2>
        </div>
      )}
      <FolderRows tree={tree} onInto={onInto} />
    </>
  );
}

export type FileListProps = Omit<PageSectionProps, "children"> & {
  /** Whose folder it is. */
  of: Folder["of"];
  read: Read<FolderFiles>;
  /** Those of them to list. */
  files: readonly FolderFile[];
  now: number;
  /** What unpins one; undefined for one that isn't pinned. */
  unpinOf?: (file: FolderFile) => (() => void) | undefined;
  /** Said under them. */
  children?: ReactNode;
};

/** Files of a folder under their heading, and why they couldn't be listed anew. */
export function FileList({ of, read, files, now, unpinOf, children, ...section }: FileListProps) {
  return (
    <PageSection {...section}>
      {read.status === "failed" && <p>{`Couldn't list the ${of}'s files: ${read.message}`}</p>}
      {files.length > 0 && (
        <ul className="task-rows">
          {files.map((file) => (
            <li key={file.path}>
              <FileRow file={file} now={now} onUnpin={unpinOf?.(file)} />
            </li>
          ))}
        </ul>
      )}
      {children}
    </PageSection>
  );
}

/** Said under a list that may not be whole. */
export const MORE = "There may be more files than these.";

type FileRowProps = {
  file: FolderFile;
  now: number;
  /** Unpins it; left out for one that isn't pinned. */
  onUnpin?: (() => void) | undefined;
};

function FileRow({ file, now, onUnpin }: FileRowProps) {
  const id = useId();
  const goTo = useGoTo();
  const to = fileRoute(file);
  const { path, bytes, modifiedAt } = file;
  return (
    <div className="task-row task-line">
      <FileKind path={path} />
      <RouteLink to={to} className="task-row-title" describedBy={onUnpin && id}>
        {path}
      </RouteLink>
      {onUnpin && <PinMark id={id} called={path} onOpen={() => goTo(to)} onUnpin={onUnpin} />}
      <span className="task-age">{`${sizeOf(bytes)} · ${since(modifiedAt, now)}`}</span>
    </div>
  );
}

/** What kind of file it is, for the eye: its name says the same. */
export const FileKind = ({ path }: { path: string }) => (
  <span className="file-kind" aria-hidden>
    {kindOf(path).tag}
  </span>
);
