import { type ReactNode, useId, useLayoutEffect, useRef } from "react";
import { RouteLink, useGoTo } from "../../shell/router.tsx";
import type { Folder, FolderFile, FolderFiles, Read } from "../../subjects/task-files.ts";
import { since } from "../fleet/line.ts";
import { PinMark } from "../PinMark.tsx";
import { PageSection, type PageSectionProps } from "../tasks/PageSection.tsx";
import { kindOf, sizeOf } from "./files.ts";
import { fileRoute } from "./folder.ts";
import "./files.css";

export type FilesSectionProps = {
  read: Read<FolderFiles>;
  now: number;
  /** The person asked for the page at its files, so it goes there once they are drawn. */
  isSought?: boolean;
};

/** The files in a task's folder, each opening in the reader; nothing where there are none. */
export function FilesSection({ read, now, isSought = false }: FilesSectionProps) {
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
  return (
    <FileList
      title="Files"
      count={more ? undefined : files?.length}
      ref={section}
      of="task"
      read={read}
      files={files ?? []}
      now={now}
    >
      {more && <p>{MORE}</p>}
    </FileList>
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
