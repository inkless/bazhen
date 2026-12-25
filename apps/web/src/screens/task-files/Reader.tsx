import { Button } from "@bazhen/web-ui/Button.tsx";
import { ErrorState } from "@bazhen/web-ui/ErrorState.tsx";
import { Sheet } from "@bazhen/web-ui/Sheet.tsx";
import { Fragment, useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { RouteLink } from "../../shell/router.tsx";
import { ScrollPane } from "../../shell/ScrollPane.tsx";
import type { Route } from "../../shell/routes.ts";
import type { FileContent, FolderFile, FolderFiles, Read } from "../../subjects/task-files.ts";
import { ago } from "../fleet/line.ts";
import { FileKind, MORE } from "./FilesSection.tsx";
import { kindOf, mainFiles, sizeOf } from "./files.ts";
import { Markdown } from "./Markdown.tsx";
import { Frame } from "./Frame.tsx";
import { type Heading, readMarkdown } from "./page.ts";
import { Picture } from "./Picture.tsx";
import { PicturesContext, marked, picturesOf, usePictures } from "./pictures.ts";
import "./files.css";

export type ReaderProps = {
  /** The task whose folder it is, and what it is called. */
  task: { readonly id: string; readonly name: string };
  list: FolderFiles;
  /** The one of `list` that is open. */
  file: FolderFile;
  /** What it holds. */
  read: Read<FileContent>;
  now: number;
  /** Why the list couldn't be read again, if it couldn't. */
  problem?: string | null;
};

const NO_PICTURES: ReadonlyMap<string, number> = new Map();

/**
 * One file of a task's folder, in the task page's place: the folder's files, the page and its
 * outline side by side, or in a narrow room the page alone, under the files agents write first and
 * a button for its outline.
 */
export function Reader({ task, list, file, read, now, problem = null }: ReaderProps) {
  const id = useId();
  const { path, bytes, modifiedAt } = file;
  const text = "data" in read && read.data?.is === "text" ? read.data.text : undefined;
  const { shown } = kindOf(path);
  const page = useMemo(
    () => (text !== undefined && shown === "markdown" ? readMarkdown(text) : undefined),
    [text, shown],
  );
  /** The one the person asked to see as its text. */
  const [asText, setAsText] = useState<string | null>(null);
  const isFramed = text !== undefined && text !== "" && shown === "html" && asText !== path;
  // The same while the list names the same files, however often one is written to.
  const named = JSON.stringify(list.files.map((one) => one.path));
  const paths = useMemo(() => new Set<unknown>(JSON.parse(named)), [named]);
  const frame = useMemo(
    () => (isFramed ? marked(text, path, (to) => paths.has(to)) : undefined),
    [isFramed, text, path, paths],
  );
  const wanted = useMemo(
    () => frame?.wanted ?? (page === undefined ? NO_PICTURES : picturesOf(page, path)),
    [frame, page, path],
  );
  const { pictures, areRead } = usePictures(list.files, wanted);
  const idOf = useCallback((slug: string) => `${id}-${slug}`, [id]);
  const goTo = useCallback(
    (slug: string) => {
      const heading = document.getElementById(idOf(slug));
      heading?.focus({ preventScroll: true });
      heading?.scrollIntoView();
    },
    [idOf],
  );
  const routeTo = useCallback(
    (to: string): Route | undefined =>
      paths.has(to) ? { name: "task-file", id: task.id, path: to } : undefined,
    [paths, task.id],
  );
  const headings = page === undefined ? [] : [...page.headings.values()];
  const written = ago(modifiedAt, now);
  return (
    <article className="reader" aria-labelledby={id}>
      <header className="reader-head">
        <RouteLink to={{ name: "task", id: task.id }} className="reader-back">
          Back<span className="reader-wide"> to the task</span>
        </RouteLink>
        <div className="reader-title">
          <h1 id={id}>{breaking(path)}</h1>
          <p>
            <span className="reader-task">{task.name}</span>
            <span className="reader-facts">
              {sizeOf(bytes)}
              {written !== "" && ` · written ${written}`}
            </span>
          </p>
        </div>
        {headings.length > 0 && <OutlineButton headings={headings} onHeading={goTo} />}
        {(frame !== undefined || asText === path) && (
          <Button onPress={() => setAsText(asText === path ? null : path)}>
            {asText === path ? "Show as a page" : "Show as text"}
          </Button>
        )}
      </header>
      <MainFiles taskId={task.id} list={list} path={path} />
      <div className="reader-room">
        <nav className="reader-files" aria-label="Files of the task">
          <ul>
            {list.files.map((one) => (
              <li key={one.path}>
                <FileLink taskId={task.id} path={one.path} />
              </li>
            ))}
          </ul>
          {list.more && <p>{MORE}</p>}
        </nav>
        <ScrollPane key={path} label={path}>
          <div className="reader-page">
            {problem !== null && <ErrorState message={problem} />}
            {read.status === "failed" && (
              <p className="reader-said">{`Can't read the file: ${read.message}`}</p>
            )}
          </div>
          {frame !== undefined && (
            <Frame page={frame} path={path} pictures={areRead ? pictures : undefined} />
          )}
          <div className="reader-page">
            {"data" in read && read.data?.is === "too-large" && (
              <p className="reader-said">
                It is too large to show here: 1 MB is the most, or 10 MB for a picture.
              </p>
            )}
            {"data" in read && read.data?.is === "neither" && (
              <p className="reader-said">
                It is neither text nor a kind of picture that can be shown here.
              </p>
            )}
            {text === "" && <p className="reader-said">The file is empty.</p>}
            {page !== undefined && (
              <PicturesContext value={pictures}>
                <Markdown page={page} path={path} idOf={idOf} routeTo={routeTo} onHeading={goTo} />
              </PicturesContext>
            )}
            {text !== undefined && page === undefined && frame === undefined && (
              <>
                {shown === "markdown" && (
                  <p className="reader-said">
                    It is too much to draw as a page, so this is its text.
                  </p>
                )}
                {isFramed && (
                  <p className="reader-said">
                    It can't be drawn here as a page, so this is its text.
                  </p>
                )}
                <pre className="reader-text">{text}</pre>
              </>
            )}
          </div>
          {"data" in read && read.data?.is === "picture" && (
            <div className="reader-picture">
              <Picture blob={read.data.blob} name={path} />
            </div>
          )}
        </ScrollPane>
        {headings.length > 0 && (
          <nav className="reader-outline" aria-label="On this page">
            <p>On this page</p>
            <Outline headings={headings} onHeading={goTo} />
          </nav>
        )}
      </div>
    </article>
  );
}

/** `path`, broken where it is too long for a line after a folder's name first. */
const breaking = (path: string) =>
  path.split(/(?<=\/)/).map((part, i) => (
    <Fragment key={i}>
      {part}
      <wbr />
    </Fragment>
  ));

const FileLink = ({ taskId, path }: { taskId: string; path: string }) => (
  <RouteLink to={{ name: "task-file", id: taskId, path }} className="reader-file">
    <FileKind path={path} />
    <span>{breaking(path)}</span>
  </RouteLink>
);

type OutlineProps = {
  headings: readonly Heading[];
  onHeading: (slug: string) => void;
};

/** The page's headings, each going to it; one under the first level is set in. */
const Outline = ({ headings, onHeading }: OutlineProps) => (
  <ul>
    {headings.map(({ slug, text, depth }) => (
      <li key={slug} data-level={Math.min(depth, 3)}>
        <button type="button" className="reader-heading" onClick={() => onHeading(slug)}>
          {text}
        </button>
      </li>
    ))}
  </ul>
);

/** The outline over the page, for a room too narrow to hold it beside. */
function OutlineButton({ headings, onHeading }: OutlineProps) {
  const [isOpen, setOpen] = useState(false);
  const chosen = useRef<string | null>(null);
  // The page takes no focus while the sheet is over it, and the sheet gives it back as it goes.
  const onGone = useCallback(() => {
    const slug = chosen.current;
    chosen.current = null;
    if (slug !== null) requestAnimationFrame(() => onHeading(slug));
  }, [onHeading]);
  return (
    <div className="reader-narrow">
      <Button onPress={() => setOpen(true)}>Outline</Button>
      <Sheet title="On this page" side="bottom" isOpen={isOpen} onOpenChange={setOpen}>
        <div className="reader-outline-sheet">
          <Outline
            headings={headings}
            onHeading={(slug) => {
              chosen.current = slug;
              setOpen(false);
            }}
          />
          <WhileDrawn onGone={onGone} />
        </div>
      </Sheet>
    </div>
  );
}

/** Calls `onGone` once it is no longer drawn. */
function WhileDrawn({ onGone }: { onGone: () => void }) {
  useEffect(() => onGone, [onGone]);
  return null;
}

/** The files agents write first, and the way to all of them, for a room with no list beside. */
function MainFiles({ taskId, list, path }: { taskId: string; list: FolderFiles; path: string }) {
  const count = list.more ? "" : `${list.files.length} `;
  const shown = mainFiles(list.files);
  return (
    <nav className="reader-main" aria-label="Main files">
      {shown.map((one) => (
        <RouteLink
          key={one.path}
          to={{ name: "task-file", id: taskId, path: one.path }}
          className="reader-chip"
        >
          {one.path}
        </RouteLink>
      ))}
      {list.files.some((one) => one.path !== path) && (
        <RouteLink to={{ name: "task", id: taskId }} className="reader-chip">
          {`All ${count}files`}
        </RouteLink>
      )}
    </nav>
  );
}
