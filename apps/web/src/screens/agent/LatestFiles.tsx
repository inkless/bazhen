import { Button } from "@bazhen/web-ui/Button.tsx";
import { type ReactNode, useState } from "react";
import type { Folder, FolderFiles, Read } from "../../subjects/task-files.ts";
import { FileRow, MORE } from "../task-files/FilesSection.tsx";
import { PageSection, type PageSectionProps } from "../tasks/PageSection.tsx";
import "../tasks/tasks.css";
import "../tasks/task-page.css";
import "./agent-task.css";

/** The most files listed before all are asked for. */
const MOST = 3;

export type LatestFilesProps = Required<Pick<PageSectionProps, "title" | "level">> & {
  folder: Folder;
  read: Read<FolderFiles>;
  now: number;
  /** All that were read are listed, not only the latest. */
  areAll?: boolean;
  /** The way to the rest, given its words, where there are more than the latest. */
  renderMore: (words: string) => ReactNode;
  /** Said under the list. */
  children?: ReactNode;
};

/** The files of a folder written to last, the newest first; nothing where there are none. */
export function LatestFiles(props: LatestFilesProps) {
  const { title, level, folder, read, now, areAll = false, renderMore, children } = props;
  if (read.status === "reading") return null;
  const { files = [], more = false } = read.data ?? {};
  if (read.status === "ready" && files.length === 0) return null;
  const isLong = more || files.length > MOST;
  const isWhole = !more && (areAll || !isLong);
  const newest = files.toSorted((a, b) => Date.parse(b.modifiedAt) - Date.parse(a.modifiedAt));
  return (
    <PageSection
      title={title}
      count={isWhole && files.length > 0 ? files.length : undefined}
      more={isLong && renderMore(more ? "All files" : `All ${files.length} files`)}
      level={level}
    >
      {read.status === "failed" && <p>{`Can't list the ${folder.of}'s files: ${read.message}`}</p>}
      {files.length > 0 && (
        <ul className="task-rows">
          {(areAll ? newest : newest.slice(0, MOST)).map((file) => (
            <li key={file.path}>
              <FileRow folder={folder} file={file} now={now} />
            </li>
          ))}
        </ul>
      )}
      {children}
    </PageSection>
  );
}

export type OwnFilesProps = Pick<LatestFilesProps, "title" | "folder" | "read" | "now">;

/** The files in an agent's own folder. No page lists them all, so they are all listed here when asked. */
export function OwnFiles({ read, ...shown }: OwnFilesProps) {
  const [areAll, setAreAll] = useState(false);
  const { files = [], more = false } = ("data" in read && read.data) || {};
  const isLong = files.length > MOST;
  return (
    <div className="agent-own-files">
      <LatestFiles
        {...shown}
        read={read}
        level={3}
        areAll={areAll}
        renderMore={(words) =>
          isLong && (
            <Button variant="link" aria-expanded={areAll} onPress={() => setAreAll(!areAll)}>
              {areAll ? "Show fewer" : words}
            </Button>
          )
        }
      >
        {more && (areAll || !isLong) && <p>{MORE}</p>}
      </LatestFiles>
    </div>
  );
}
