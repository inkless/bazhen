import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Skeleton } from "@bazhen/web-ui/Skeleton.tsx";
import { type ComponentType, type ReactNode, useRef } from "react";
import { useFindable } from "../../shell/find-in-page.ts";
import {
  type Folder,
  type FolderFile,
  type FolderFiles,
  type Read,
  useFolderFile,
} from "../../subjects/task-files.ts";
import { kindOf } from "./files.ts";
import { Reader, type ReaderProps } from "./Reader.tsx";

/** What is said in a file's place, and the folder it isn't in. */
export type MissingFile = { title: string; folder: Folder };

/** Said of a file a list doesn't name, where the list may not be whole. */
export const NOT_LISTED = "The file isn't among those listed, and there may be more than these.";

type Found = {
  list: FolderFiles;
  file: FolderFile;
  /** Why the list couldn't be read again, if it couldn't. */
  problem: string | null;
};

export type FileOfProps = {
  folder: Folder;
  /** The files of the folder. */
  files: Read<FolderFiles>;
  path: string;
  /** Drawn where the list doesn't name the file. */
  Missing: ComponentType<MissingFile>;
  children: (found: Found) => ReactNode;
};

/** Why the files of the folder couldn't be listed, or not again, if they couldn't. */
export const unlisted = ({ of }: Folder, files: Read<FolderFiles>): string | null =>
  files.status === "failed" ? `Couldn't list the ${of}'s files: ${files.message}` : null;

/** Stands where a file will be, whose words can be asked for already. */
export function LoadingFile() {
  useFindable(useRef(null), null, true);
  return <Skeleton label="Loading the file" />;
}

/** What `children` draws of the file at `path` of the folder, once the folder's own list names it. */
export function FileOf({ folder, files, path, Missing, children }: FileOfProps) {
  if (files.status === "reading") return <LoadingFile />;
  const { of } = folder;
  const list = files.data;
  const problem = unlisted(folder, files);
  if (list === undefined) return <ErrorState message={problem ?? ""} />;
  const file = list.files.find((one) => one.path === path);
  if (file === undefined) {
    const title = list.more ? NOT_LISTED : `There's no such file in the ${of}'s folder.`;
    return <Missing title={title} folder={folder} />;
  }
  return children({ list, file, problem });
}

/** The file in the reader, read at the address its list gives it: no address of the app picks what is read. */
export const OpenFile = (props: Omit<ReaderProps, "read">) => (
  <Reader {...props} read={useFolderFile(props.file, kindOf(props.file.path).shown === "html")} />
);
