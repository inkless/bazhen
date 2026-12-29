/** What the Notebook's first page shows of a project: what was written last, or its folders. */
export type Shows = "latest" | "folders";

/** How the person left the first page for one choice of project. */
export interface ProjectView {
  readonly shows: Shows;
  /** The folders open in it, each by its path in the notebook with a slash at its end. */
  readonly open: readonly string[];
}

/** How this device shows the Notebook. */
export interface NotebookViewState {
  /** How wide the files beside a page were made, in px; null for as wide as is usual. */
  readonly width: number | null;
  /** How wide the answers to a page's decisions were made, the same way. */
  readonly answersWidth: number | null;
  /** By what is picked in the switch of projects, those changed last at the end. */
  readonly views: Readonly<Record<string, ProjectView>>;
}

export interface NotebookViewStore {
  readonly current: () => NotebookViewState;
  /** The view of what is `picked`, whether the person changed it or not. */
  readonly of: (picked: string) => ProjectView;
  readonly show: (picked: string, shows: Shows) => void;
  readonly open: (picked: string, folders: readonly string[]) => void;
  readonly size: (px: number | null) => void;
  readonly sizeAnswers: (px: number | null) => void;
  /** Calls `wake` on each change, until the returned stop. */
  readonly watch: (wake: () => void) => () => void;
}

/** Where it is kept: the host's storage, of which this layer sees no more than this. */
interface ViewStorage {
  readonly read: (key: string) => string | null;
  readonly write: (key: string, value: string) => void;
}

export const NOTEBOOK_VIEW_KEY = "bazhen.notebook";

/** The least width the files beside a page can have, in px. */
export const LEAST_FILES = 200;

/** The least width the answers to a page's decisions can have, in px. */
export const LEAST_ANSWERS = 300;

/** The most that is kept: projects come and go, and so do folders. */
const MOST_VIEWS = 100;
const MOST_OPEN = 500;

const NEW: ProjectView = { shows: "latest", open: [] };

function parsed(stored: string | null): unknown {
  try {
    return JSON.parse(stored ?? "null");
  } catch {
    return null;
  }
}

const part = (of: unknown, name: string): unknown => Reflect.get(Object(of), name);

const isText = (value: unknown): value is string => typeof value === "string";

function viewOf(value: unknown): ProjectView {
  const open = part(value, "open");
  return {
    shows: part(value, "shows") === "folders" ? "folders" : "latest",
    open: Array.isArray(open) ? open.filter(isText) : [],
  };
}

const widthOf = (value: unknown, least: number): number | null =>
  Number.isInteger(value) && Number(value) >= least ? Number(value) : null;

/** What is stored says, each part by itself, of which any may be missing or unreadable. */
function kept(stored: string | null): NotebookViewState {
  const value = parsed(stored);
  const views = Object.entries(Object(part(value, "views")));
  return {
    width: widthOf(part(value, "width"), LEAST_FILES),
    answersWidth: widthOf(part(value, "answersWidth"), LEAST_ANSWERS),
    views: Object.fromEntries(views.map(([picked, view]) => [picked, viewOf(view)])),
  };
}

export function createNotebookView(storage: ViewStorage): NotebookViewStore {
  let state = kept(storage.read(NOTEBOOK_VIEW_KEY));
  const wakes = new Set<() => void>();
  /**
   * Makes the one change, here and in what is stored now: another window may have changed another part
   * since. What this window shows stays as it is, whatever that one did.
   */
  const change = (made: (last: NotebookViewState) => NotebookViewState) => {
    const now = made(state);
    if (JSON.stringify(now) === JSON.stringify(state)) return;
    state = now;
    const stored = made(kept(storage.read(NOTEBOOK_VIEW_KEY)));
    storage.write(NOTEBOOK_VIEW_KEY, JSON.stringify(stored));
    for (const wake of wakes) wake();
  };
  const of = (picked: string) => state.views[picked] ?? NEW;
  const changeView = (picked: string, next: Partial<ProjectView>) => {
    const { shows, open } = of(picked);
    if (JSON.stringify({ shows, open, ...next }) === JSON.stringify({ shows, open })) return;
    change(({ views, ...last }) => {
      const { [picked]: before = NEW, ...others } = views;
      const all = [...Object.entries(others), [picked, { ...before, ...next }] as const];
      return { ...last, views: Object.fromEntries(all.slice(-MOST_VIEWS)) };
    });
  };
  return {
    current: () => state,
    of,
    show: (picked, shows) => changeView(picked, { shows }),
    open: (picked, folders) => changeView(picked, { open: folders.slice(-MOST_OPEN) }),
    size: (width) => change((last) => ({ ...last, width })),
    sizeAnswers: (answersWidth) => change((last) => ({ ...last, answersWidth })),
    watch(wake) {
      wakes.add(wake);
      return () => {
        wakes.delete(wake);
      };
    },
  };
}
