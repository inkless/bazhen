import { usePinFile } from "../../shell/pin-file.ts";
import { LATEST, newest, opensAt } from "../../subjects/notebook.ts";
import {
  type Folder,
  type FolderFile,
  type FolderFiles,
  isDrawable,
  type Read,
} from "../../subjects/task-files.ts";
import { FolderLink } from "../notebook/FolderLink.tsx";
import { FileRow } from "../task-files/FilesSection.tsx";
import { PageSection, type PageSectionProps } from "../tasks/PageSection.tsx";
import "../tasks/tasks.css";
import "../tasks/task-page.css";
import "./agent-task.css";

export type LatestFilesProps = Required<Pick<PageSectionProps, "title" | "level">> & {
  folder: Folder;
  read: Read<FolderFiles>;
  /** Reads the folder again, as once one of its files was unpinned. */
  readAgain: () => void;
  now: number;
};

/**
 * The files of a folder that are pinned, then those of the rest written to last, the newest first, and the
 * way to all of them, in the notebook; nothing where there are none.
 */
export function LatestFiles({ title, level, folder, read, readAgain, now }: LatestFilesProps) {
  const pin = usePinFile(readAgain);
  if (!isDrawable(read)) return null;
  const { files = [], more = false, pinned = [] } = read.data ?? {};
  if (read.status !== "failed" && files.length === 0) return null;
  const isPinned = ({ address }: FolderFile) => pinned.includes(address);
  const latest = [
    ...pinned.flatMap((address) => files.find((file) => file.address === address) ?? []),
    ...newest(files, now)
      .filter((file) => !isPinned(file))
      .slice(0, LATEST),
  ];
  const first = opensAt(files, now);
  const isLong = more || files.length > latest.length;
  return (
    <PageSection
      title={title}
      count={!isLong && files.length > 0 ? files.length : undefined}
      more={
        isLong &&
        first !== undefined && (
          // A file opens in Details' place, but this leads to the notebook.
          <FolderLink first={first} className="task-link">
            {more ? "All files" : `All ${files.length} files`}
          </FolderLink>
        )
      }
      level={level}
    >
      {read.status === "failed" && (
        <p>{`Couldn't list the ${folder.of}'s files: ${read.message}`}</p>
      )}
      {latest.length > 0 && (
        <ul className="task-rows">
          {latest.map((file) => (
            <li key={file.path}>
              <FileRow
                file={file}
                now={now}
                onUnpin={isPinned(file) ? () => pin(file, false) : undefined}
              />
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
