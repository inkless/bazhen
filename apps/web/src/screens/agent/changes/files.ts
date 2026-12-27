import type {
  AgentChangesResponse,
  ChangedFile,
  RepositoryChanges,
} from "../../../subjects/changes.ts";
import type { Quoted } from "../../../subjects/comments.ts";

/** Lines added and removed, over some files. */
export interface Counts {
  readonly files: number;
  readonly added: number;
  readonly removed: number;
}

/** A changed file as Changes lists it. */
export interface FileRow {
  /** Its own among all of the agent's. */
  readonly id: string;
  /** The folder of its repository. */
  readonly repository: string;
  readonly file: ChangedFile;
  /** The last part of its path, and the folders before it. */
  readonly name: string;
  readonly folder: string;
  /** What is said in place of its lines, or null for one whose lines show. */
  readonly instead: string | null;
  /** Whether its lines are there to be shown, though they don't show at first. */
  readonly isClosed: boolean;
  /** What its repository is called and has, on the first of its files, where there are several. */
  readonly heads: { readonly name: string; readonly counts: Counts } | null;
}

const LOCK_FILES: ReadonlySet<string> = new Set([
  "bun.lock",
  "cargo.lock",
  "composer.lock",
  "deno.lock",
  "flake.lock",
  "gemfile.lock",
  "go.sum",
  "gradle.lockfile",
  "mix.lock",
  "npm-shrinkwrap.json",
  "package-lock.json",
  "package.resolved",
  "pdm.lock",
  "pipfile.lock",
  "pnpm-lock.yaml",
  "podfile.lock",
  "poetry.lock",
  "pubspec.lock",
  "uv.lock",
  "yarn.lock",
]);

/** What a file with no line changed says for itself. */
const UNCHANGED_LINES = {
  added: "An empty file",
  deleted: "An empty file",
  modified: "Only its permissions changed",
  renamed: "Only its name changed",
} as const;

const said = (instead: string | null, isClosed = false) => ({ instead, isClosed });

function insteadOf(file: ChangedFile, name: string): Pick<FileRow, "instead" | "isClosed"> {
  if (file.text === undefined) {
    return said(file.added === undefined ? "Not text" : "Too large to show");
  }
  if (!file.added && !file.removed) return said(UNCHANGED_LINES[file.change]);
  return LOCK_FILES.has(name.toLowerCase()) ? said("A lock file", true) : said(null);
}

/** The lines added and removed over `files`; one that isn't text has none. */
export function countsOf(files: readonly ChangedFile[]): Counts {
  let added = 0;
  let removed = 0;
  for (const file of files) {
    added += file.added ?? 0;
    removed += file.removed ?? 0;
  }
  return { files: files.length, added, removed };
}

/** A file, by its repository's folder and its path there. */
export type FileAt = Pick<Quoted, "repository" | "path">;

/** A file's own id among all of an agent's. */
export const fileId = ({ repository, path }: FileAt): string => JSON.stringify([repository, path]);

const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/** Where the file at `at` is in `changes`: at its new path once it is renamed. */
export function movedTo<T extends FileAt>({ repositories }: AgentChangesResponse, at: T): T {
  const files = repositories.find(({ folder }) => folder === at.repository)?.files ?? [];
  if (files.some(({ path }) => path === at.path)) return at;
  const renamed = files.find(({ from }) => from === at.path);
  return renamed === undefined ? at : { ...at, path: renamed.path };
}

/** Those of `files` that `changes` doesn't list, each once. */
export function unlisted(
  { repositories }: AgentChangesResponse,
  files: readonly FileAt[],
): readonly FileAt[] {
  const listed = new Set(
    repositories.flatMap(({ folder, files: changed }) =>
      changed.map(({ path }) => fileId({ repository: folder, path })),
    ),
  );
  const left = files.filter((file) => !listed.has(fileId(file)));
  return [
    ...new Map(
      left.map(({ repository, path }) => {
        const file = { repository, path };
        return [fileId(file), file];
      }),
    ).values(),
  ];
}

/**
 * Every changed file, a repository's together, in the order the daemon gives, then those of `kept`,
 * which it no longer lists but which have comments.
 */
export function rowsOf(
  { repositories }: AgentChangesResponse,
  kept: readonly FileAt[] = [],
): readonly FileRow[] {
  const listed = new Set(repositories.map(({ folder }) => folder));
  const others = [...new Set(kept.map(({ repository }) => repository))]
    .filter((folder) => !listed.has(folder))
    .map((folder): RepositoryChanges => ({ folder, name: nameOf(folder), files: [] }));
  const all = [...repositories, ...others];
  return all.flatMap(({ folder: repository, name: repositoryName, files, failed }) => {
    const shown = files.map((file) => ({ file, ...insteadOf(file, nameOf(file.path)) }));
    const gone = kept
      .filter((one) => one.repository === repository)
      .map(({ path }) => ({
        file: { path, change: "modified" } as const,
        ...said(failed === undefined ? "No longer changed" : "Can't be read now"),
      }));
    return [...shown, ...gone].map(({ file, instead, isClosed }, at) => ({
      id: fileId({ repository, path: file.path }),
      repository,
      file,
      name: nameOf(file.path),
      folder: file.path.slice(0, Math.max(file.path.lastIndexOf("/"), 0)),
      instead,
      isClosed,
      heads: at === 0 && all.length > 1 ? { name: repositoryName, counts: countsOf(files) } : null,
    }));
  });
}

/** The repositories whose changes couldn't be read. */
export const failedIn = ({ repositories }: AgentChangesResponse): readonly RepositoryChanges[] =>
  repositories.filter(({ failed }) => failed !== undefined);

/** "1 file", "3 files". */
export const filesWord = (count: number): string => (count === 1 ? "1 file" : `${count} files`);

/** A file as it stands in the scrolled changes, from their top. */
export interface Placed {
  readonly id: string;
  readonly top: number;
}

/** How far the changes are scrolled. */
export interface Scrolled {
  readonly top: number;
  readonly height: number;
  readonly end: number;
}

/**
 * The file being read: the last whose head has reached the top. One `pressed` in the list near the
 * end can't be brought to the top, so it is the one for as long as it is in sight there.
 */
export function readAt(
  placed: readonly Placed[],
  { top, height, end }: Scrolled,
  pressed: string | null,
): string | null {
  const asked = placed.find(({ id }) => id === pressed);
  const isAtEnd = top + height >= end - 1;
  if (asked !== undefined && isAtEnd && asked.top >= top) return asked.id;
  return (placed.findLast((one) => one.top <= top + 1) ?? placed[0])?.id ?? null;
}
