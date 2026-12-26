import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import type { ComponentType } from "react";
import { type FolderFiles, type Read, useTaskFile } from "../../subjects/task-files.ts";
import { Reader, type ReaderProps } from "./Reader.tsx";

/** What is said in a file's place, and the id of its task. */
export type MissingFile = { title: string; id: string };

export type FileOfProps = Pick<ReaderProps, "task" | "now" | "aside"> & {
  /** The files of the task's folder. */
  files: Read<FolderFiles>;
  path: string;
  /** Drawn where the list doesn't name the file. */
  Missing: ComponentType<MissingFile>;
};

/**
 * The file at `path` of a task's folder. Only one the task's own list names is opened, at the
 * address the list gives it, so an address of the app never picks what is read.
 */
export function FileOf({ files, path, Missing, ...shown }: FileOfProps) {
  if (files.status === "reading") return <Skeleton label="Loading the file" />;
  const list = files.data;
  const problem =
    files.status === "failed" ? `Can't list the task's files: ${files.message}` : null;
  if (list === undefined) return <ErrorState message={problem ?? ""} />;
  const file = list.files.find((one) => one.path === path);
  if (file === undefined) {
    const title = list.more
      ? "The file isn't among those listed, and there may be more than these."
      : "There's no such file in the task's folder.";
    return <Missing title={title} id={shown.task.id} />;
  }
  return <OpenFile {...shown} list={list} file={file} problem={problem} />;
}

const OpenFile = (props: Omit<ReaderProps, "read">) => (
  <Reader {...props} read={useTaskFile(props.file)} />
);
