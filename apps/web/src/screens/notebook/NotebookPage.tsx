import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { type ReactNode, useId, useMemo } from "react";
import { Mark } from "../../shell/Mark.tsx";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { calledOf, LATEST, nameOf, newest, opensAt } from "../../subjects/notebook.ts";
import type { FolderFile, Notebook, NotebookFolder } from "../../subjects/task-files.ts";
import { ListPage, ListSection } from "../list/ListPage.tsx";
import { ALL, ProjectSwitch } from "../list/ProjectSwitch.tsx";
import { FileRow } from "../task-files/FilesSection.tsx";
import type { NotebookChoices } from "./choices.tsx";
import { FolderLink } from "./FolderLink.tsx";
import { found, isOwn, MOST_FOUND, type Picked, projectsOf, shownOf } from "./folders.ts";
import "../tasks/tasks.css";
import "../tasks/task-page.css";
import "./notebook.css";

export type NotebookPageProps = Pick<NotebookChoices, "pick" | "query" | "find"> & {
  picked: Picked;
  /** Left out until it is read. */
  notebook?: Notebook | undefined;
  /** The names of the person's projects in their order, null for no project. */
  known: readonly (string | null)[];
  /** The clock the files' ages are counted to. */
  now: number;
  /** Drawn above the folders: what is loading, or what went wrong. */
  children?: ReactNode;
};

const NO_PROJECT = "No project";
const NO_FOLDERS: readonly NotebookFolder[] = [];

/** Every folder of the notebook, of one project or of all, with its newest files, and a box that finds a file. */
export function NotebookPage({
  picked,
  pick,
  query,
  find,
  notebook,
  known,
  now,
  children,
}: NotebookPageProps) {
  const { folders = NO_FOLDERS, more = false } = notebook ?? {};
  const shown = useMemo(() => shownOf(folders, picked, now), [folders, picked, now]);
  const isFinding = query.trim() !== "";
  const hits = useMemo(
    () => (isFinding ? found(shown, query, now) : undefined),
    [isFinding, shown, query, now],
  );
  const isNone = notebook !== undefined && (hits?.folders ?? shown).length === 0;
  return (
    <ListPage
      title="Notebook"
      sections="Folders of the notebook"
      choice={
        <ProjectSwitch
          title="Show files of"
          projects={projectsOf(folders, known, picked).map((one) => ({
            id: idOf(one),
            name: one === "none" ? NO_PROJECT : one.project,
          }))}
          selected={idOf(picked)}
          onSelect={(id) => pick(pickedBy(id))}
        />
      }
      search={
        notebook === undefined
          ? "later"
          : { label: "Find a file by name", value: query, onChange: find }
      }
    >
      {children}
      {isNone && isFinding && <EmptyState title="No file here has that in its name." />}
      {isNone && !isFinding && (
        <div className="mark-page">
          <Mark />
          <p className="mark-page-title">{noneIn(picked)}</p>
        </div>
      )}
      {hits === undefined
        ? shown.map((folder) => (
            <FolderCard key={folder.path} folder={folder} picked={picked} now={now} />
          ))
        : hits.folders.map(({ folder, files }) => (
            <FolderCard key={folder.path} folder={folder} picked={picked} now={now} found={files} />
          ))}
      {hits?.isCut && (
        <p>{`Only the first ${MOST_FOUND} files found are shown. Type more of the name.`}</p>
      )}
      {more && (
        <p>
          The notebook is too large to list whole, so some files are missing here. Each still opens
          at its address.
        </p>
      )}
    </ListPage>
  );
}

/** What is said where there is no folder at all. */
function noneIn(picked: Picked): string {
  if (picked === "all") return "Nothing is written in the notebook yet.";
  if (picked === "none") return "Nothing is written outside a project yet.";
  return `Nothing is written in ${picked.project} yet.`;
}

const PROJECT = "project:";

/** What the switch calls what is `picked`. */
const idOf = (picked: Picked) =>
  typeof picked === "object" ? `${PROJECT}${picked.project}` : picked === "all" ? ALL : picked;

/** What the switch's `id` picks. */
const pickedBy = (id: string): Picked =>
  id === ALL ? "all" : id === "none" ? "none" : { project: id.slice(PROJECT.length) };

type FolderCardProps = {
  folder: NotebookFolder;
  picked: Picked;
  now: number;
  /** Those of its files that were found; its newest are drawn where none are looked for. */
  found?: readonly FolderFile[];
};

function FolderCard({ folder, picked, now, found: hits }: FolderCardProps) {
  const heading = useId();
  const { task, project, files, more } = folder;
  const { id, name } = calledOf(folder);
  const called = nameOf(folder);
  const isProject = isOwn(folder);
  const shown = hits ?? newest(files, now).slice(0, LATEST);
  const first = opensAt(files, now);
  const isLong = hits === undefined && (more || files.length > shown.length);
  const all = more
    ? "All files"
    : files.length === 1
      ? "Its one file"
      : `All ${files.length} files`;
  return (
    <ListSection
      id={heading}
      title={
        <>
          {task === null ? (
            name
          ) : (
            <RouteLink to={taskRoute(task.id, task.shortId ?? null)} className="notebook-task">
              {id === null ? (
                name
              ) : (
                <>
                  {id} <span className="notebook-task-title">{name}</span>
                </>
              )}
            </RouteLink>
          )}
        </>
      }
      aside={
        isProject ? (
          <span>its own folder, read by every agent in it</span>
        ) : (
          picked === "all" && <span>{project ?? NO_PROJECT}</span>
        )
      }
      more={
        isLong &&
        first !== undefined && (
          <FolderLink first={first} className="task-link" label={`${all} of ${called}`}>
            {all}
          </FolderLink>
        )
      }
    >
      {shown.length > 0 && (
        <ul className="task-rows">
          {shown.map((file) => (
            <li key={file.path}>
              <FileRow file={file} now={now} />
            </li>
          ))}
        </ul>
      )}
    </ListSection>
  );
}
