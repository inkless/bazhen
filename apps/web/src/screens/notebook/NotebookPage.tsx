import { Button } from "@bazhen/web-ui/Button.tsx";
import { EmptyState } from "@bazhen/web-ui/EmptyState.tsx";
import { Menu, type MenuEntry } from "@bazhen/web-ui/Menu.tsx";
import { SearchField } from "@bazhen/web-ui/SearchField.tsx";
import { type ReactNode, useId, useMemo } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { taskRoute } from "../../shell/routes.ts";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import { calledOf, LATEST, nameOf, newest, opensAt } from "../../subjects/notebook.ts";
import type { FolderFile, Notebook, NotebookFolder } from "../../subjects/task-files.ts";
import { since } from "../fleet/line.ts";
import { FileKind } from "../task-files/FilesSection.tsx";
import { fileRoute } from "../task-files/folder.ts";
import type { NotebookChoices } from "./choices.tsx";
import { FolderLink } from "./FolderLink.tsx";
import { found, isOwn, MOST_FOUND, type Picked, projectsOf, shownOf } from "./folders.ts";
import "./notebook.css";

export type NotebookPageProps = Pick<NotebookChoices, "pick" | "query" | "find"> & {
  picked: Picked;
  /** Left out until it is read. */
  notebook?: Notebook | undefined;
  /** The names of the person's projects, in their order. */
  known: readonly string[];
  /** The clock the files' ages are counted to. */
  now: number;
  /** Drawn above the folders: what is loading, or what went wrong. */
  children?: ReactNode;
};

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
  const id = useId();
  const { folders = NO_FOLDERS, more = false } = notebook ?? {};
  const shown = useMemo(() => shownOf(folders, picked, now), [folders, picked, now]);
  const isFinding = query.trim() !== "";
  const hits = useMemo(
    () => (isFinding ? found(shown, query, now) : undefined),
    [isFinding, shown, query, now],
  );
  const isNone = notebook !== undefined && (hits?.folders ?? shown).length === 0;
  return (
    <section className="notebook" aria-labelledby={id}>
      <header className="notebook-head">
        <h1 id={id}>Notebook</h1>
        <ProjectPicker picked={picked} onPick={pick} projects={projectsOf(folders, known)} />
        <SearchField
          label="Find a file by name"
          hideLabel
          placeholder="Find a file by name"
          value={query}
          onChange={find}
        />
      </header>
      <ScrollPane label="Folders of the notebook">
        <div className="notebook-folders">
          {children}
          {isNone && (
            <EmptyState title={isFinding ? "No file here has that in its name." : noneIn(picked)} />
          )}
          {hits === undefined
            ? shown.map((folder) => (
                <FolderCard key={folder.path} folder={folder} picked={picked} now={now} />
              ))
            : hits.folders.map(({ folder, files }) => (
                <FolderCard
                  key={folder.path}
                  folder={folder}
                  picked={picked}
                  now={now}
                  found={files}
                />
              ))}
          {hits?.isCut && (
            <p>{`Only the first ${MOST_FOUND} files found are shown. Type more of the name.`}</p>
          )}
          {more && (
            <p>
              The notebook is too large to list whole, so some files are missing here. Each still
              opens at its address.
            </p>
          )}
        </div>
      </ScrollPane>
    </section>
  );
}

/** What is said where there is no folder at all. */
function noneIn(picked: Picked): string {
  if (picked === "all") return "Nothing is written in the notebook yet.";
  if (picked === "none") return "Nothing is written outside a project yet.";
  return `Nothing is written in ${picked.project} yet.`;
}

const ALL = { id: "all", label: "All projects" } as const;
const NONE = { id: "none", label: "No project" } as const;
const PROJECT = "project:";

type PickerProps = {
  picked: Picked;
  onPick: (picked: Picked) => void;
  projects: readonly string[];
};

function ProjectPicker({ picked, onPick, projects }: PickerProps) {
  const label =
    typeof picked === "object" ? picked.project : { all: ALL, none: NONE }[picked].label;
  const items: MenuEntry[] = [
    ALL,
    { id: "after-all", separator: true },
    ...projects.map((name) => ({ id: `${PROJECT}${name}`, label: name })),
    ...(projects.length > 0 ? [{ id: "before-none", separator: true } as const] : []),
    NONE,
  ];
  return (
    <Menu
      trigger={
        <Button icon="folder" aria-label={`Folders of: ${label}`}>
          {label}
        </Button>
      }
      items={items}
      selectedKey={typeof picked === "object" ? `${PROJECT}${picked.project}` : picked}
      onSelectionChange={(key) =>
        onPick(key === "all" || key === "none" ? key : { project: key.slice(PROJECT.length) })
      }
    />
  );
}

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
    <section className="notebook-folder" aria-labelledby={heading}>
      <header>
        <h2 id={heading}>
          {picked === "all" && !isProject && (
            <span className="notebook-project">{`${project ?? NONE.label} · `}</span>
          )}
          {id !== null && <span className="notebook-id">{`${id} `}</span>}
          {name}
        </h2>
        {isProject && <p>its own folder, read by every agent in it</p>}
        {task !== null && (
          <RouteLink
            to={taskRoute(task.id, task.shortId ?? null)}
            className="notebook-link"
            label={`Go to the task ${called}`}
          >
            Go to the task
          </RouteLink>
        )}
      </header>
      {shown.length > 0 && (
        <ul>
          {shown.map((file) => (
            <li key={file.path}>
              <FileKind path={file.path} />
              <RouteLink to={fileRoute(file)} className="notebook-file">
                {file.path}
              </RouteLink>
              <span className="notebook-age">{since(file.modifiedAt, now)}</span>
            </li>
          ))}
        </ul>
      )}
      {isLong && first !== undefined && (
        <p>
          <FolderLink first={first} className="notebook-link" label={`${all} of ${called}`}>
            {all}
          </FolderLink>
        </p>
      )}
    </section>
  );
}
