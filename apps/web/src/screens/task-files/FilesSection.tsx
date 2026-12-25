import { useId } from "react";
import { RouteLink } from "../../shell/router.tsx";
import type { FolderFile, FolderFiles, Read } from "../../subjects/task-files.ts";
import { since } from "../fleet/line.ts";
import { kindOf, sizeOf } from "./files.ts";
import "./files.css";

export type FilesSectionProps = {
  /** The task whose folder it is, as an address names it: its short id where it has one. */
  taskId: string;
  read: Read<FolderFiles>;
  /** Whether to say so where there are none: an ended task that has none leaves the section out. */
  saysNone: boolean;
  now: number;
};

/** The files in a task's folder, each opening in the reader. */
export function FilesSection({ taskId, read, saysNone, now }: FilesSectionProps) {
  const id = useId();
  const { files, more = false } = ("data" in read && read.data) || {};
  const isNone = files !== undefined && files.length === 0 && !more && read.status === "ready";
  if (read.status === "reading" || (isNone && !saysNone)) return null;
  return (
    <section className="task-section" aria-labelledby={id}>
      <header className="task-section-head">
        <h2 id={id}>Files</h2>
      </header>
      {read.status === "failed" && <p>{`Can't list the task's files: ${read.message}`}</p>}
      {files !== undefined && files.length > 0 && (
        <ul className="task-rows">
          {files.map((file) => (
            <li key={file.path}>
              <FileRow taskId={taskId} file={file} now={now} />
            </li>
          ))}
        </ul>
      )}
      {isNone && <p>No files yet.</p>}
      {more && <p>{MORE}</p>}
    </section>
  );
}

/** Said under a list that may not be whole. */
export const MORE = "There may be more files than these.";

function FileRow({ taskId, file, now }: { taskId: string; file: FolderFile; now: number }) {
  const { path, bytes, modifiedAt } = file;
  return (
    <div className="task-row file-row">
      <FileKind path={path} />
      <RouteLink to={{ name: "task-file", id: taskId, path }} className="task-row-title">
        {path}
      </RouteLink>
      <span className="task-row-age file-facts">
        <span>{sizeOf(bytes)}</span>
        <span>{since(modifiedAt, now)}</span>
      </span>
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
