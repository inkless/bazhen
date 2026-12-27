import { useLayoutEffect, useRef } from "react";
import { RouteLink } from "../../shell/router.tsx";
import type { FolderFile, FolderFiles, Read } from "../../subjects/task-files.ts";
import { since } from "../fleet/line.ts";
import { PageSection } from "../tasks/PageSection.tsx";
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
    <PageSection title="Files" count={more ? undefined : files?.length} ref={section}>
      {read.status === "failed" && <p>{`Can't list the task's files: ${read.message}`}</p>}
      {files !== undefined && files.length > 0 && (
        <ul className="task-rows">
          {files.map((file) => (
            <li key={file.path}>
              <FileRow file={file} now={now} />
            </li>
          ))}
        </ul>
      )}
      {more && <p>{MORE}</p>}
    </PageSection>
  );
}

/** Said under a list that may not be whole. */
export const MORE = "There may be more files than these.";

export type FileRowProps = { file: FolderFile; now: number };

export function FileRow({ file, now }: FileRowProps) {
  const { path, bytes, modifiedAt } = file;
  return (
    <div className="task-row task-line">
      <FileKind path={path} />
      <RouteLink to={fileRoute(file)} className="task-row-title">
        {path}
      </RouteLink>
      <span className="task-age">{`${sizeOf(bytes)} · ${since(modifiedAt, now)}`}</span>
    </div>
  );
}

/** What kind of file it is, for the eye: its name says the same. */
export function FileKind({ path }: { path: string }) {
  const { tag, shown } = kindOf(path);
  return (
    <span className="file-kind" data-tone={shown === "text" ? "neutral" : "accent"} aria-hidden>
      {tag}
    </span>
  );
}
