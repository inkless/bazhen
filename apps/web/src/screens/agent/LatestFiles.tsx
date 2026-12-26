import { LinksTaken, RouteLink } from "../../shell/router.tsx";
import { LATEST, newest, opensAt } from "../../subjects/notebook.ts";
import type { Folder, FolderFiles, Read } from "../../subjects/task-files.ts";
import { FileRow } from "../task-files/FilesSection.tsx";
import { fileRoute } from "../task-files/folder.ts";
import { PageSection, type PageSectionProps } from "../tasks/PageSection.tsx";
import "../tasks/tasks.css";
import "../tasks/task-page.css";
import "./agent-task.css";

const NONE_TAKEN = () => false;

export type LatestFilesProps = Required<Pick<PageSectionProps, "title" | "level">> & {
  folder: Folder;
  read: Read<FolderFiles>;
  now: number;
};

/**
 * The files of a folder written to last, the newest first, and the way to all of them, in the notebook;
 * nothing where there are none.
 */
export function LatestFiles({ title, level, folder, read, now }: LatestFilesProps) {
  if (read.status === "reading") return null;
  const { files = [], more = false } = read.data ?? {};
  if (read.status === "ready" && files.length === 0) return null;
  const latest = newest(files, now).slice(0, LATEST);
  const first = opensAt(files, now);
  const isLong = more || files.length > latest.length;
  return (
    <PageSection
      title={title}
      count={!isLong && files.length > 0 ? files.length : undefined}
      more={
        isLong &&
        first !== undefined && (
          // A file opens in Details' place, but this leads to the folder's page.
          <LinksTaken value={NONE_TAKEN}>
            <RouteLink to={fileRoute(first)} className="task-link">
              {more ? "All files" : `All ${files.length} files`}
            </RouteLink>
          </LinksTaken>
        )
      }
      level={level}
    >
      {read.status === "failed" && <p>{`Can't list the ${folder.of}'s files: ${read.message}`}</p>}
      {latest.length > 0 && (
        <ul className="task-rows">
          {latest.map((file) => (
            <li key={file.path}>
              <FileRow file={file} now={now} />
            </li>
          ))}
        </ul>
      )}
    </PageSection>
  );
}

export type OwnFilesProps = Omit<LatestFilesProps, "level">;

/** The files in an agent's own folder. */
export const OwnFiles = (props: OwnFilesProps) => (
  <div className="agent-own-files">
    <LatestFiles {...props} level={3} />
  </div>
);
